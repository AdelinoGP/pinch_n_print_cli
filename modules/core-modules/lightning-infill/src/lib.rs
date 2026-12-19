// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/Lightning/Generator.cpp
// Original code owner: Ultimaker B.V. (Copyright (c) 2021 Ultimaker B.V.)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Lightning sparse infill sampler module.
//!
//! The canonical lightning algorithm commits tree-edge segments to the layer
//! paint view. This module samples those segments into raw sparse-infill paths.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, Point3WithWidth};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::preparation::PreparedPlanView;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use crate::kernel::KernelPlan;
use crate::planning_input::{
    canonical_width_as_f32, canonical_widths_from_views, require_host_canonical_width,
};
use crate::private_plan::{decode_layer_piece, piece_name};

// The relocated bodies keep the host copy's surface, including helpers reached
// only by the kernel's own tests and by the isolated feasibility kernel
// (`Generator::{get_trees_for_layer, take_committed_segments}`,
// `DistanceField::unsupported_count`, `Layer::new`) and the never-constructed
// `KernelError::Unimplemented`. Inside this private module those members are
// unreachable from the ordinary entry point, so dead-code detection stays
// scoped here. The original migration freeze no longer applies; later fixes
// may change these bodies.
#[allow(dead_code)]
mod kernel;
mod planning_input;
mod preparation;
mod private_plan;
mod projection;

/// Lightning sparse infill sampler.
pub struct LightningInfill {
    /// Infill density (fraction 0.0 to 1.0; read from the canonical percent
    /// key `sparse_infill_density` and divided by 100).
    density: f32,
    /// Extrusion line width in millimeters.
    line_width: f32,
}

impl LightningInfill {
    /// Returns the configured infill density.
    pub fn density(&self) -> f32 {
        self.density
    }

    /// Returns the configured line width.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }
}

#[slicer_module(preparation)]
impl LayerModule for LightningInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Canonical `sparse_infill_density` is coPercent (default 20 = 20%);
        // resolve the literal percent against base 100 and divide by 100 to
        // recover the density fraction. (Wayfinder ticket 107 standardised
        // the key to Orca's name and percent representation.) The registry
        // seeds every declared key's default into a bound view, so an absent
        // key is a contract violation, not a configurable fallback (packet 06
        // fail-closed semantics; mirrors arachne-perimeters).
        let density = config.require_abs_value("sparse_infill_density", 100.0)? as f32 / 100.0;

        // Packet 05 (MX-024): the declared nozzle is the single from-config
        // base for the role-width context and both absolute-width reads.
        let nozzle_diameter = config.require_float("nozzle_diameter")?;

        // The `width` closure below keeps its literal `0.0` arms: they are the
        // documented canonical auto-0 sentinel (packet 185 AC-5), not
        // configurable defaults — `resolve_role_width` routes a zero role
        // width through the already-expanded base width.
        let width = |key: &str, fallback: f32| match config.get(key) {
            Some(ConfigValue::Float(w)) => *w as f32,
            Some(ConfigValue::Int(w)) => *w as f32,
            _ => fallback,
        };

        let line_width = slicer_core::flow::resolve_role_width(
            ExtrusionRole::SparseInfill,
            false,
            false,
            &slicer_core::flow::RoleWidthContext {
                // Packet 185 (AC-5): absent `line_width` is the canonical
                // auto-0 sentinel (1.125 × nozzle), not the legacy 0.4 mm.
                line_width: width("line_width", 0.0),
                nozzle_diameter: nozzle_diameter as f32,
                // Packet 06 (AC-3): both keys are declared
                // `float_or_percent` with `base_key = "nozzle_diameter"`
                // in the manifest, so a bound view always holds them;
                // a missing value is a contract violation, not a fallback.
                bridge_line_width: config.require_abs_value("bridge_line_width", nozzle_diameter)?
                    as f32,
                initial_layer_line_width: config
                    .require_abs_value("initial_layer_line_width", nozzle_diameter)?
                    as f32,
                sparse_infill_line_width: width("sparse_infill_line_width", 0.0),
                ..Default::default()
            },
        );

        Ok(Self {
            density,
            line_width,
        })
    }

    fn run_infill(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut InfillOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // Sparse paths carry the neutral speed factor: the emitted feedrate is
        // the host FeedrateConfig::sparse_infill_speed decision (the same raw
        // `sparse_infill_speed` key this module used to divide against a
        // private BASE_SPEED, which double-counted user-set values through the
        // shared source). Wayfinder ticket 114 retired the module-side factor
        // base; the host owns the role speed, matching rectilinear-infill.
        let speed_factor = 1.0;
        // The plan arrives as this layer's private piece (D3). No paint-view
        // segment read remains: the piece is the only plan source. The read is
        // lazy so a module that holds no sparse-fill region on this layer emits
        // nothing without demanding a plan it would not use; a holding region
        // still fails loudly instead of degrading to an empty layer through a
        // host fallback.
        let mut plan: Option<KernelPlan> = None;

        slicer_sdk::host::with_canonical_lightning_widths(
            canonical_widths_from_views(std::iter::once(config)),
            || -> Result<(), ModuleError> {
                for region in regions {
                    output.begin_region(
                        region.object_id(),
                        *region.region_id(),
                        region.variant_chain(),
                    );
                    if !region.should_emit(ExtrusionRole::SparseInfill)
                        || region.sparse_infill_area().is_empty()
                    {
                        continue;
                    }
                    if plan.is_none() {
                        plan = Some(read_layer_plan(layer_index)?);
                    }
                    let plan = plan.as_ref().expect("plan read for a holding region");

                    let z = region.z();
                    // Exact source query: the full `(object_id, region_id, ordered
                    // variant_chain)` must match the committed plan entry. A pair-only
                    // lookup is never a fallback; an empty chain is the exact identity
                    // for a genuinely chain-less source, never a wildcard.
                    let segments: Vec<[slicer_ir::Point2; 2]> = plan
                        .entries
                        .iter()
                        .filter(|entry| {
                            entry.global_layer_index == layer_index as i32
                                && entry.object_id == *region.object_id()
                                && entry.region_id == *region.region_id()
                                && entry.variant_chain.as_slice() == region.variant_chain()
                        })
                        .flat_map(|entry| entry.tree_edge_segments.iter().copied())
                        .collect();

                    let canonical_width = require_host_canonical_width(region.object_id())?;
                    let line_width = canonical_width_as_f32(region.object_id(), canonical_width)?;
                    for polyline in chain_tree_segments(&segments) {
                        let points = polyline
                            .iter()
                            .map(|point| Point3WithWidth {
                                x: slicer_ir::units_to_mm(point.x),
                                y: slicer_ir::units_to_mm(point.y),
                                z,
                                width: line_width,
                                flow_factor: 1.0,
                                overhang_quartile: None,
                                overhang_distance_mm: None,
                                dist_to_top_mm: 0.0,
                            })
                            .collect();

                        output
                            .push_sparse_path(ExtrusionPath3D {
                                points,
                                role: ExtrusionRole::SparseInfill,
                                speed_factor,
                                tool_index: None,
                                order_lock: None,
                            })
                            .map_err(|error| {
                                ModuleError::fatal(
                                    57413,
                                    format!("lightning sparse path emission: {error}"),
                                )
                            })?;
                    }
                }

                Ok(())
            },
        )
    }
}

/// Recover the generator's polylines from the ordered tree-edge segments.
///
/// The plan carries directed two-point segments because the prepared-piece wire
/// format pins four i64 coordinates per edge. The planner appends each
/// `Node::convertToPolylines` result contiguously, so a run of segments whose
/// end matches the next start is one branch polyline. Emitting that run as one
/// extrusion path restores canonical's line-per-branch shape instead of one
/// travel-separated path per edge.
pub(crate) fn chain_tree_segments(
    segments: &[[slicer_ir::Point2; 2]],
) -> Vec<Vec<slicer_ir::Point2>> {
    let mut lines = Vec::new();
    let mut current: Vec<slicer_ir::Point2> = Vec::new();
    for [start, end] in segments {
        match current.last() {
            Some(last) if last == start => current.push(*end),
            _ => {
                if current.len() > 1 {
                    lines.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                current.extend([*start, *end]);
            }
        }
    }
    if current.len() > 1 {
        lines.push(current);
    }
    lines
}

/// Read and decode the prepared piece for one layer.
///
/// `PreparedPlanView::current()` is the call-local view the ordinary stage runs
/// under; the piece name is the module's own `lightning-layer-{index}` spelling,
/// and the decoder is this module's, so neither the host nor the SDK interprets
/// the bytes.
fn read_layer_plan(layer_index: u32) -> Result<KernelPlan, ModuleError> {
    let name = piece_name(layer_index as i32);
    let view = PreparedPlanView::current().map_err(ModuleError::from)?;
    let piece = view.require(&name)?;
    let len = piece.len().map_err(ModuleError::from)?;
    let bytes = piece.read(0, len).map_err(ModuleError::from)?;
    decode_layer_piece(&name, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chained_segments_recover_branch_polylines() {
        let point = |x| slicer_ir::Point2 { x, y: 0 };
        let lines = chain_tree_segments(&[
            [point(0), point(1)],
            [point(1), point(2)],
            [point(10), point(11)],
        ]);
        assert_eq!(
            lines,
            vec![
                vec![point(0), point(1), point(2)],
                vec![point(10), point(11)],
            ]
        );
    }

    #[test]
    fn from_config_defaults() {
        // Packet 06 (AC-3): `bridge_line_width` / `initial_layer_line_width`
        // are contract-required reads (`require_abs_value` over the declared
        // nozzle base); this bound view holds them at 0.4 with its declared
        // 0.4 mm nozzle fixture.
        let mut values = std::collections::HashMap::new();
        values.insert("bridge_line_width".into(), ConfigValue::Float(0.4));
        values.insert("initial_layer_line_width".into(), ConfigValue::Float(0.4));
        // Packet 04 (TASK-565): the host expands the line_width auto-0
        // sentinel (1.125 × nozzle_diameter) before guests see the view, so
        // a bound view already holds the expanded width (0.45 at the
        // module's declared 0.4 mm nozzle fixture). Seed the bound value; the
        // production auto-expansion lives host-side now.
        values.insert("line_width".into(), ConfigValue::Float(0.45));
        // Declared keys (lightning-infill.toml) seeded at their manifest
        // defaults, mirroring the production `seed_registry_defaults` step.
        // Canonical percent key: 20 = 20%.
        values.insert("sparse_infill_density".into(), ConfigValue::Float(20.0));
        values.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
        let config = ConfigView::from_map(values);
        let module = LightningInfill::from_config(&config).unwrap();
        assert!((module.density - 0.2).abs() < 0.001);
        // Packet 185 (AC-5): a bound view's line_width resolves to the
        // canonical auto width 1.125 × nozzle_diameter (0.45 at the module's
        // declared 0.4 mm nozzle fixture), not the legacy 0.4 mm default.
        assert!((module.line_width - 0.45).abs() < 0.001);
    }

    #[test]
    fn from_config_uses_declared_nozzle_for_both_percent_bases() {
        fn config(nozzle_diameter: f64, percent_key: &str) -> ConfigView {
            let mut values = std::collections::HashMap::new();
            values.insert("bridge_line_width".into(), ConfigValue::Float(0.4));
            values.insert("initial_layer_line_width".into(), ConfigValue::Float(0.4));
            values.insert(
                percent_key.into(),
                ConfigValue::FloatOrPercent {
                    value: 150.0,
                    is_percent: true,
                },
            );
            values.insert("line_width".into(), ConfigValue::Float(0.45));
            values.insert("sparse_infill_density".into(), ConfigValue::Float(20.0));
            values.insert(
                "nozzle_diameter".into(),
                ConfigValue::Float(nozzle_diameter),
            );
            ConfigView::from_map(values)
        }

        for percent_key in ["bridge_line_width", "initial_layer_line_width"] {
            let module = LightningInfill::from_config(&config(0.6, percent_key))
                .expect("150% resolves against the declared 0.6 mm nozzle");
            assert!((module.line_width - 0.45).abs() < 0.001);

            let error = match LightningInfill::from_config(&config(0.0, percent_key)) {
                Ok(_) => panic!("a percent base of zero must not fall back to 0.4 mm"),
                Err(error) => error,
            };
            assert!(error.fatal);
            assert!(error.message.contains(percent_key));
        }
    }

    #[test]
    fn from_config_requires_the_declared_nozzle() {
        let mut values = std::collections::HashMap::new();
        values.insert("bridge_line_width".into(), ConfigValue::Float(0.4));
        values.insert("initial_layer_line_width".into(), ConfigValue::Float(0.4));
        values.insert("line_width".into(), ConfigValue::Float(0.45));
        values.insert("sparse_infill_density".into(), ConfigValue::Float(20.0));
        let error = match LightningInfill::from_config(&ConfigView::from_map(values)) {
            Ok(_) => panic!("a missing declared nozzle must not fall back to 0.4 mm"),
            Err(error) => error,
        };
        assert!(error.fatal);
        assert!(error.message.contains("nozzle_diameter"));
    }
}
