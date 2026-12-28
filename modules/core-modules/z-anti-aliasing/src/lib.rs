// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/ContourZ.cpp
// Additional portion (volumetric extrusion ratio): src/libslic3r/GCode.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Z Anti-Aliasing (ZAA) contouring module for the `PostPass::LayerFinalization`
//! stage. Ports canonical `PrintObject::contour_z` (`PrintObject.cpp`) and
//! `ContourZ.cpp::Layer::make_contour_z`, driving the pure
//! `slicer_core::algos::z_anti_aliasing` kernel from per-layer batched `+Z`
//! mesh raycasts.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::HashMap;

use slicer_core::algos::z_anti_aliasing::{
    contour_path_with_hits, is_eligible_role, raycast_samples, ZaaParams, ZaaRaycastHit,
};
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, Point3WithWidth};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host_batch::{raycast_z_up_hit_batch, RaycastRequest};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{
    EntityMutation, FinalizationModule, FinalizationOutputBuilder, LayerCollectionView,
};

/// Canonical `zaa_min_z` default (mm).
const DEFAULT_ZAA_MIN_Z_MM: f64 = 0.05;
/// Canonical `zaa_minimize_perimeter_height` default (degrees).
const DEFAULT_MINIMIZE_PERIMETER_HEIGHT_DEG: f64 = 35.0;
/// Fallback layer height (mm) when a layer has no positive Z step from the
/// previous layer.
const DEFAULT_LAYER_HEIGHT_MM: f64 = 0.2;
/// Module-local fatal error code: contoured point below the canonical 0.1 mm floor.
const ERR_LOW_Z: u32 = 1;
/// Module-local fatal error code: finalization builder rejected a mutation.
const ERR_MODIFY_REJECTED: u32 = 2;

/// Z Anti-Aliasing contouring module.
pub struct ZAntiAliasing {
    /// Stage-level `zaa_enabled` fallback.
    zaa_enabled: bool,
    /// Stage-level `zaa_min_z` fallback (mm).
    zaa_min_z: f64,
    /// Stage-level `zaa_minimize_perimeter_height` fallback (degrees).
    zaa_minimize_perimeter_height: f64,
}

fn view_bool(view: Option<&ConfigView>, key: &str, fallback: bool) -> bool {
    let Some(view) = view else {
        return fallback;
    };
    view.get_bool(key).unwrap_or(fallback)
}

fn view_float(view: Option<&ConfigView>, key: &str, fallback: f64) -> f64 {
    let Some(view) = view else {
        return fallback;
    };
    match view.get(key) {
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }) => *value,
        _ => fallback,
    }
}

#[derive(Debug)]
struct PlannedEntity {
    entity_id: u64,
    role: ExtrusionRole,
    points: Vec<Point3WithWidth>,
    params: ZaaParams,
    offsets: std::ops::Range<usize>,
}

#[slicer_module]
impl FinalizationModule for ZAntiAliasing {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self {
            zaa_enabled: config.get_bool("zaa_enabled").unwrap_or(false),
            zaa_min_z: view_float(Some(config), "zaa_min_z", DEFAULT_ZAA_MIN_Z_MM),
            zaa_minimize_perimeter_height: view_float(
                Some(config),
                "zaa_minimize_perimeter_height",
                DEFAULT_MINIMIZE_PERIMETER_HEIGHT_DEG,
            ),
        })
    }

    fn run_finalization(
        &self,
        layers: &[LayerCollectionView],
        output: &mut FinalizationOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let mut previous_z: Option<f32> = None;
        for layer in layers {
            let print_z = f64::from(layer.z());
            let layer_index = layer.layer_index();
            let height = match previous_z {
                Some(prev) if print_z - f64::from(prev) > 0.0 => print_z - f64::from(prev),
                _ => DEFAULT_LAYER_HEIGHT_MM,
            };
            previous_z = Some(layer.z());

            // Canonical `PrintObject::contour_z` starts at layer index 1 to
            // avoid build-plate collisions.
            if layer_index == 0 {
                continue;
            }
            let entities = layer.ordered_entities();
            if entities.is_empty() {
                continue;
            }

            // Resolve per-entity region configs once; also derive each object's
            // effective `min(zaa_min_z)` across its enabled regions.
            let mut region_configs: Vec<Option<ConfigView>> = Vec::with_capacity(entities.len());
            let mut object_min_z: HashMap<String, f64> = HashMap::new();
            for entity in entities {
                let cfg = output.config_for_region(&entity.region_key);
                let enabled = view_bool(cfg.as_ref(), "zaa_enabled", self.zaa_enabled);
                if enabled {
                    let min_z = view_float(cfg.as_ref(), "zaa_min_z", self.zaa_min_z);
                    object_min_z
                        .entry(entity.region_key.object_id.clone())
                        .and_modify(|current| {
                            if min_z < *current {
                                *current = min_z;
                            }
                        })
                        .or_insert(min_z);
                }
                region_configs.push(cfg);
            }

            let mut requests: Vec<RaycastRequest> = Vec::new();
            let mut planned: Vec<PlannedEntity> = Vec::new();
            for (entity, cfg) in entities.iter().zip(region_configs.iter()) {
                if !is_eligible_role(&entity.path.role) || entity.path.points.len() < 2 {
                    continue;
                }
                let enabled = view_bool(cfg.as_ref(), "zaa_enabled", self.zaa_enabled);
                if !enabled {
                    continue;
                }
                let Some(&min_z) = object_min_z.get(&entity.region_key.object_id) else {
                    continue;
                };
                let samples = raycast_samples(&entity.path.points);
                if samples.is_empty() {
                    continue;
                }
                let slice_z = print_z - height + min_z;
                let start = requests.len();
                for (x, y) in &samples {
                    requests.push(RaycastRequest {
                        object_id: entity.region_key.object_id.clone(),
                        x: *x as f32,
                        y: *y as f32,
                        start_z: slice_z as f32,
                    });
                }
                let end = requests.len();
                planned.push(PlannedEntity {
                    entity_id: entity.entity_id,
                    role: entity.path.role.clone(),
                    points: entity.path.points.clone(),
                    params: ZaaParams {
                        layer_index,
                        entity_id: entity.entity_id,
                        print_z,
                        slice_z,
                        height,
                        min_z,
                        minimize_perimeter_height_deg: view_float(
                            cfg.as_ref(),
                            "zaa_minimize_perimeter_height",
                            self.zaa_minimize_perimeter_height,
                        ),
                    },
                    offsets: start..end,
                });
            }
            if planned.is_empty() {
                continue;
            }

            // One batched `+Z` raycast for the whole layer (ADR-0081).
            let raw_hits = raycast_z_up_hit_batch(&requests);
            let hits: Vec<Option<ZaaRaycastHit>> = raw_hits
                .into_iter()
                .map(|hit| {
                    hit.map(|hit| ZaaRaycastHit {
                        distance: f64::from(hit.distance),
                        normal: [
                            f64::from(hit.normal.x),
                            f64::from(hit.normal.y),
                            f64::from(hit.normal.z),
                        ],
                    })
                })
                .collect();

            for entity in planned {
                let entity_hits = &hits[entity.offsets.clone()];
                let contoured = contour_path_with_hits(
                    &entity.role,
                    &entity.points,
                    &entity.params,
                    entity_hits,
                )
                .map_err(|error| match error {
                    slicer_core::algos::z_anti_aliasing::ZaaError::LowZ {
                        layer_index,
                        entity_id,
                        new_z,
                    } => ModuleError::fatal(
                        ERR_LOW_Z,
                        format!(
                            "z-anti-aliasing: GCode: very low z (layer {layer_index}, entity {entity_id}, z = {new_z} mm)"
                        ),
                    ),
                })?;
                if let Some(points) = contoured {
                    output
                        .modify_entity(
                            layer_index,
                            entity.entity_id,
                            EntityMutation::SetContouredPathPoints(points),
                        )
                        .map_err(|message| {
                            ModuleError::fatal(
                                ERR_MODIFY_REJECTED,
                                format!("z-anti-aliasing: {message}"),
                            )
                        })?;
                }
            }
        }
        Ok(())
    }
}
