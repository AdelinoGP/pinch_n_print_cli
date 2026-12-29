//! Pre-slice print validator module (`com.core.print-validator`).
//!
//! Implements `PrepassModule::run_mesh_analysis` for the
//! `PrePass::MeshAnalysis` stage. Reads `bed_exclude_area`, pre-filters
//! objects by their host-reported XY bounds, probes a 1.0 mm grid inside the
//! exclusion polygon with batched downward raycasts, and fails the slice
//! fatally when an object occupies excluded space.
//!
//! Canonical OrcaSlicer validates each model volume's 2D convex hull against
//! `get_bed_excluded_area` in `Print::validate` (`Print.cpp`). A module at
//! this stage cannot see mesh triangles, so this port probes the excluded
//! region on a 1.0 mm grid through `raycast-z-down` (DIV-1). A degenerate or
//! absent polygon excludes nothing and never fails a slice.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{ConfigValue, ConfigView};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host;
use slicer_sdk::host_batch::{raycast_z_down_batch, RaycastRequest};
use slicer_sdk::prepass_builders::MeshAnalysisOutput;
use slicer_sdk::prepass_types::ObjectId;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PrepassModule;

/// Manifest key holding the excluded bed polygon.
pub const BED_EXCLUDE_AREA_KEY: &str = "bed_exclude_area";

/// Grid pitch (mm) for probing the excluded region.
const PROBE_PITCH_MM: f32 = 1.0;
/// Distance (mm) above the object's max Z at which each downward probe starts.
const PROBE_START_Z_CLEARANCE_MM: f32 = 1.0;
/// Fatal code for an object occupying `bed_exclude_area`.
const ERR_BED_EXCLUDED_COLLISION: u32 = 1;
/// Fatal code for an unavailable `object_bounds` host service.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 2;

/// Pre-slice print validator module.
pub struct PrintValidator;

#[slicer_module]
impl PrepassModule for PrintValidator {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_mesh_analysis(
        &self,
        objects: &[ObjectId],
        _output: &mut MeshAnalysisOutput,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let polygon = parse_bed_exclude_area(config);
        if polygon.len() < 3 {
            // Absent, empty, single-point or malformed polygon: nothing is
            // excluded (canonical `get_bed_excluded_area` on the default
            // single point is degenerate, and a malformed config must never
            // fail a slice).
            return Ok(());
        }
        let Some((excl_min_x, excl_min_y, excl_max_x, excl_max_y)) = polygon_bounds(&polygon)
        else {
            return Ok(());
        };

        for object_id in objects {
            let bounds = host::object_bounds(object_id).map_err(|error| {
                ModuleError::fatal(
                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                    format!(
                        "bed_exclude_area validation requires the '{}' host service for object '{object_id}': {error}",
                        error.service
                    ),
                )
            })?;
            let (obj_min_x, obj_min_y, obj_max_x, obj_max_y) =
                (bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y);
            if !obj_min_x.is_finite()
                || !obj_min_y.is_finite()
                || !obj_max_x.is_finite()
                || !obj_max_y.is_finite()
            {
                continue;
            }
            if !rectangles_overlap(
                obj_min_x, obj_min_y, obj_max_x, obj_max_y, excl_min_x, excl_min_y, excl_max_x,
                excl_max_y,
            ) {
                // Cheap reject: the object cannot touch the exclusion polygon,
                // so it costs zero raycasts.
                continue;
            }

            let ix0 = obj_min_x.max(excl_min_x);
            let iy0 = obj_min_y.max(excl_min_y);
            let ix1 = obj_max_x.min(excl_max_x);
            let iy1 = obj_max_y.min(excl_max_y);
            let nx = ((ix1 - ix0) / PROBE_PITCH_MM).floor().max(0.0) as u32;
            let ny = ((iy1 - iy0) / PROBE_PITCH_MM).floor().max(0.0) as u32;
            let start_z = {
                let lifted = bounds.max.z + PROBE_START_Z_CLEARANCE_MM;
                if lifted.is_finite() {
                    lifted
                } else {
                    bounds.max.z
                }
            };

            let mut requests = Vec::new();
            for ix in 0..=nx {
                let x = ix0 + ix as f32 * PROBE_PITCH_MM;
                for iy in 0..=ny {
                    let y = iy0 + iy as f32 * PROBE_PITCH_MM;
                    if point_in_polygon(x, y, &polygon) {
                        requests.push(RaycastRequest {
                            object_id: object_id.clone(),
                            x,
                            y,
                            start_z,
                        });
                    }
                }
            }
            if requests.is_empty() {
                continue;
            }

            let batch_results = raycast_z_down_batch(&requests);
            let results: Vec<Option<f32>> = if batch_results.len() == requests.len() {
                batch_results
            } else {
                // Fallback to the single-point host service if the batch
                // response is malformed.
                requests
                    .iter()
                    .map(|request| {
                        host::raycast_z_down(
                            &request.object_id,
                            request.x,
                            request.y,
                            request.start_z,
                        )
                    })
                    .collect()
            };

            for (request, hit) in requests.iter().zip(results) {
                if let Some(hit_z) = hit {
                    return Err(ModuleError::fatal(
                        ERR_BED_EXCLUDED_COLLISION,
                        format!(
                            "object '{object_id}' occupies {BED_EXCLUDE_AREA_KEY}: sample point ({:.3}, {:.3}) hit at z={:.3}",
                            request.x, request.y, hit_z
                        ),
                    ));
                }
            }
        }

        Ok(())
    }
}

/// Parse `bed_exclude_area` into a polygon of millimetre point pairs.
///
/// Accepts interleaved floats (`[x0, y0, ...]`) plus Orca point strings
/// (`"20x20"` via [`slicer_ir::parse_orca_point_string`]). Returns an empty
/// vector for any absent or malformed value so callers treat it as
/// "nothing excluded".
fn parse_bed_exclude_area(config: &ConfigView) -> Vec<(f32, f32)> {
    let Some(ConfigValue::List(items)) = config.get(BED_EXCLUDE_AREA_KEY) else {
        return Vec::new();
    };
    let mut raw: Vec<f64> = Vec::with_capacity(items.len() * 2);
    for item in items {
        match item {
            ConfigValue::Float(value) if value.is_finite() => raw.push(*value),
            ConfigValue::Int(value) => raw.push(*value as f64),
            ConfigValue::String(text) => {
                if let Some((x, y)) = slicer_ir::parse_orca_point_string(text) {
                    raw.push(x);
                    raw.push(y);
                } else if let Ok(value) = text.trim().parse::<f64>() {
                    if value.is_finite() {
                        raw.push(value);
                    } else {
                        return Vec::new();
                    }
                } else {
                    return Vec::new();
                }
            }
            ConfigValue::List(_) => return Vec::new(),
            _ => return Vec::new(),
        }
    }
    if raw.len() < 6 || !raw.len().is_multiple_of(2) {
        return Vec::new();
    }
    let mut polygon = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks_exact(2) {
        let x = pair[0] as f32;
        let y = pair[1] as f32;
        if !x.is_finite() || !y.is_finite() {
            return Vec::new();
        }
        polygon.push((x, y));
    }
    polygon
}

/// Axis-aligned bounding rectangle of a polygon, if non-empty.
fn polygon_bounds(polygon: &[(f32, f32)]) -> Option<(f32, f32, f32, f32)> {
    let &(first_x, first_y) = polygon.first()?;
    let mut min_x = first_x;
    let mut min_y = first_y;
    let mut max_x = first_x;
    let mut max_y = first_y;
    for &(x, y) in &polygon[1..] {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    Some((min_x, min_y, max_x, max_y))
}

/// Inclusive rectangle-overlap test (touching edges overlap).
fn rectangles_overlap(
    a_min_x: f32,
    a_min_y: f32,
    a_max_x: f32,
    a_max_y: f32,
    b_min_x: f32,
    b_min_y: f32,
    b_max_x: f32,
    b_max_y: f32,
) -> bool {
    a_max_x >= b_min_x && a_min_x <= b_max_x && a_max_y >= b_min_y && a_min_y <= b_max_y
}

/// Even-odd point-in-polygon predicate, boundary-inclusive.
///
/// Mirrors `wipe-tower`'s `point_in_polygon` (same on-edge tolerance and
/// `slicer_ir::polygon_predicate::point_in_ring_f32` core) so the two
/// `bed_exclude_area` consumers agree on what "inside" means.
fn point_in_polygon(px: f32, py: f32, polygon: &[(f32, f32)]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        // On-edge: if the point lies on the segment, treat as inside.
        let on_edge = {
            let cross = (xj - xi) * (py - yi) - (yj - yi) * (px - xi);
            let dot = (px - xi) * (xj - xi) + (py - yi) * (yj - yi);
            let len2 = (xj - xi) * (xj - xi) + (yj - yi) * (yj - yi);
            cross.abs() < 1e-4 && dot >= 0.0 && dot <= len2
        };
        if on_edge {
            return true;
        }
        j = i;
    }
    let points: Vec<[f32; 2]> = polygon.iter().map(|&(x, y)| [x, y]).collect();
    slicer_ir::polygon_predicate::point_in_ring_f32(&points, px, py)
}
