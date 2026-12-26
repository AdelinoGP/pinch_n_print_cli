// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/Ironing.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Surface ironing module.
//!
//! Implements `LayerModule::run_support_postprocess` for the `Layer::SupportPostProcess` stage.
//! Generates low-flow rectilinear passes over top surfaces to smooth them.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{
    ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point3WithWidth, SupportEntry,
    SupportRole,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::config_predicates::required_percent_magnitude;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::{SliceRegionView, SupportPlanView};

/// Default base speed used for normalizing speed factors (mm/s).
const BASE_SPEED: f32 = 50.0;

/// Surface ironing module.
///
/// Produces low-flow rectilinear scan lines over top surfaces (infill areas
/// from perimeter regions) to smooth them, using `ExtrusionRole::Ironing`.
pub struct SupportSurfaceIroning {
    support_ironing: bool,
    support_ironing_speed: f32,
    support_ironing_flow: f32,
    support_ironing_spacing: f32,
    line_width: f32,
}

impl SupportSurfaceIroning {
    /// Whether support-surface ironing is enabled.
    pub fn support_ironing(&self) -> bool {
        self.support_ironing
    }

    /// Support ironing speed in mm/s.
    pub fn support_ironing_speed(&self) -> f32 {
        self.support_ironing_speed
    }

    /// Ironing flow multiplier (canonical `support_ironing_flow`, 10% default).
    pub fn support_ironing_flow(&self) -> f32 {
        self.support_ironing_flow
    }

    /// Ironing line spacing in mm.
    pub fn support_ironing_spacing(&self) -> f32 {
        self.support_ironing_spacing
    }

    /// Extrusion line width in mm.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Generate ironing scan lines for a single ExPolygon.
    fn fill_expolygon(
        &self,
        expoly: &ExPolygon,
        z: f32,
        speed_factor: f32,
    ) -> Vec<ExtrusionPath3D> {
        let line_spacing = slicer_ir::mm_to_units(self.support_ironing_spacing);

        // Collect all edges (contour + holes)
        let mut edges: Vec<(i64, i64, i64, i64)> = Vec::new();
        collect_edges(&expoly.contour.points, &mut edges);
        for hole in &expoly.holes {
            collect_edges(&hole.points, &mut edges);
        }

        // Compute bounding box
        let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
        let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
        for &(x1, y1, x2, y2) in &edges {
            min_x = min_x.min(x1).min(x2);
            max_x = max_x.max(x1).max(x2);
            min_y = min_y.min(y1).min(y2);
            max_y = max_y.max(y1).max(y2);
        }

        if min_x >= max_x || min_y >= max_y || line_spacing <= 0 {
            return Vec::new();
        }

        // Generate horizontal scan lines
        let mut paths = Vec::new();
        let mut scan_y = min_y;

        while scan_y < max_y {
            // Find intersections with all edges
            let mut x_intersections: Vec<i64> = Vec::new();

            for &(x1, y1, x2, y2) in &edges {
                if y1 == y2 {
                    continue;
                }
                let (edge_min_y, edge_max_y) = if y1 < y2 { (y1, y2) } else { (y2, y1) };

                // Include the lower endpoint and exclude the upper endpoint.
                if scan_y < edge_min_y || scan_y >= edge_max_y {
                    continue;
                }
                let x = x1 as f64 + (scan_y - y1) as f64 * (x2 - x1) as f64 / (y2 - y1) as f64;
                x_intersections.push(x.round() as i64);
            }

            x_intersections.sort();

            // Pair intersections as enter/exit segments
            let mut i = 0;
            while i + 1 < x_intersections.len() {
                let x_start = x_intersections[i];
                let x_end = x_intersections[i + 1];

                if x_start == x_end {
                    i += 2;
                    continue;
                }

                let start = Point3WithWidth {
                    x: slicer_ir::units_to_mm(x_start),
                    y: slicer_ir::units_to_mm(scan_y),
                    z,
                    width: self.line_width,
                    flow_factor: self.support_ironing_flow,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                };
                let end = Point3WithWidth {
                    x: slicer_ir::units_to_mm(x_end),
                    y: slicer_ir::units_to_mm(scan_y),
                    z,
                    width: self.line_width,
                    flow_factor: self.support_ironing_flow,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                };

                paths.push(ExtrusionPath3D {
                    points: vec![start, end],
                    role: ExtrusionRole::Ironing,
                    speed_factor,
                    tool_index: None,
                    order_lock: None,
                });

                i += 2;
            }

            scan_y += line_spacing;
        }

        paths
    }
}

#[slicer_module]
impl LayerModule for SupportSurfaceIroning {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required reads (config-scope-resolution plan): every key below is
        // declared in `support-surface-ironing.toml`, so the bound view always
        // holds its registry default. A missing key is a contract violation,
        // not a fallback — `require_*` failures convert to fatal `ModuleError`s.
        Ok(Self {
            support_ironing: config.require_bool("support_ironing")?,
            support_ironing_speed: config.require_float("support_ironing_speed")? as f32,
            // Canonical `coPercent`: the magnitude is divided by 100 at
            // consumption (`ConfigOptionPercent::get_abs_value`).
            support_ironing_flow: required_percent_magnitude(config, "support_ironing_flow")?
                / 100.0,
            support_ironing_spacing: config.require_float("support_ironing_spacing")? as f32,
            line_width: config.require_float("line_width")? as f32,
        })
    }

    fn run_support_postprocess(
        &self,
        _layer_index: u32,
        regions: &[SliceRegionView],
        prior_support: &[SupportEntry],
        _support_queries: &SupportPlanView,
        output: &mut SupportOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.support_ironing {
            return Ok(());
        }

        // Forward every prior SupportIR entry before emitting this module's
        // ironing paths, so a LayerStageCommit::SupportPostProcess replacement
        // never discards support-linker's linked body or interface/raft output.
        for entry in prior_support {
            output.begin_region(&entry.object_id, entry.region_id, &entry.variant_chain);
            for path in &entry.paths {
                match entry.role {
                    SupportRole::SupportBody | SupportRole::Ironing => {
                        output.push_support_path(path.clone())
                    }
                    SupportRole::TopInterface => output.push_interface_path(path.clone(), true),
                    SupportRole::BottomInterface => {
                        output.push_base_interface_path(path.clone(), false)
                    }
                    SupportRole::Raft => output.push_raft_path(path.clone()),
                }
                .map_err(|message| ModuleError::fatal(2, message))?;
            }
        }

        let speed_factor = self.support_ironing_speed / BASE_SPEED;

        for region in regions {
            // Tag every path pushed below with this region's identity. Without
            // it the builder leaves `current_origin` unset, the host commits
            // through the untagged branch of `convert_support_output_with_plan`
            // (empty object_id / family_id), and the native leg diverges from
            // the wasm leg — which recovers an origin anyway via the host's
            // `touch_slice_region` fallback on the first view accessor call.
            // This is the region's ONE `begin_region` call:
            // `SupportOutputBuilder::begin_region`'s contract is "call once per
            // region before pushing that region's support output", and it must
            // cover empty regions too (they push nothing but still iterate).
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            let z = region.z();

            let polygons = region.polygons();
            if polygons.is_empty() {
                continue;
            }

            for expoly in polygons {
                let paths = self.fill_expolygon(expoly, z, speed_factor);
                for path in paths {
                    // A rejected push (e.g. a capacity-limited builder) is
                    // fatal, never discarded: dropping it would silently lose
                    // ironing output (MX-012).
                    output
                        .push_support_path(path)
                        .map_err(|message| ModuleError::fatal(2, message))?;
                }
            }
        }

        Ok(())
    }
}

/// Collect edges from a polygon's point list as (x1, y1, x2, y2) tuples.
fn collect_edges(points: &[slicer_ir::Point2], edges: &mut Vec<(i64, i64, i64, i64)>) {
    let n = points.len();
    if n < 2 {
        return;
    }
    for i in 0..n {
        let j = (i + 1) % n;
        edges.push((points[i].x, points[i].y, points[j].x, points[j].y));
    }
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_config_defaults() {
        // Required-read baseline (config-scope-resolution plan): the
        // classified match-arm fallbacks are now `require_*`, so the view
        // holds every declared key at its manifest default (a bound view
        // always does — the registry seeds each declared default).
        let mut fields = std::collections::HashMap::new();
        fields.insert(
            "support_ironing".to_string(),
            slicer_ir::ConfigValue::Bool(false),
        );
        fields.insert(
            "support_ironing_speed".to_string(),
            slicer_ir::ConfigValue::Float(30.0),
        );
        fields.insert(
            "support_ironing_flow".to_string(),
            slicer_ir::ConfigValue::Percent(10.0),
        );
        fields.insert(
            "support_ironing_spacing".to_string(),
            slicer_ir::ConfigValue::Float(0.1),
        );
        fields.insert("line_width".to_string(), slicer_ir::ConfigValue::Float(0.4));
        let config = ConfigView::from_map(fields);
        let module = SupportSurfaceIroning::from_config(&config).unwrap();
        assert!(!module.support_ironing);
        assert!((module.support_ironing_speed - 30.0).abs() < 0.001);
        assert!((module.support_ironing_flow - 0.1).abs() < 0.001);
        assert!((module.support_ironing_spacing - 0.1).abs() < 0.001);
        assert!((module.line_width - 0.4).abs() < 0.001);
    }
}
