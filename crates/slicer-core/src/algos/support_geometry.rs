// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/SupportMaterial.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Support geometry computation algorithms.
//!
//! Computes coarse support layer boundaries from `LayerPlanIR` and produces
//! a `SupportGeometryIR`.

use std::collections::{BTreeSet, HashMap};

use slicer_ir::{
    ExPolygon, LayerPlanIR, ObjectId, PaintValue, RegionId, ResolvedConfig, SliceIR,
    SupportGeometryIR, SupportGeometryKey,
};

/// Structured support geometry computation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupportGeometryBuiltinError {
    /// `LayerPlanIR` is not yet committed to the blackboard.
    NoLayerPlan,
    /// `MeshIR` is not available.
    NoMesh,
    /// `SliceIR` is not committed (PrePass::Slice must run first).
    MissingSliceIR,
}

impl std::fmt::Display for SupportGeometryBuiltinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoLayerPlan => write!(f, "LayerPlanIR not committed"),
            Self::NoMesh => write!(f, "MeshIR not available"),
            Self::MissingSliceIR => write!(
                f,
                "PrePass::Slice must commit SliceIR before PrePass::SupportGeometry"
            ),
        }
    }
}

impl std::error::Error for SupportGeometryBuiltinError {}

/// Precompute, for each object, the set of global layer indices at which a
/// support layer boundary should be emitted.
pub fn build_emit_schedule(layer_plan: &LayerPlanIR) -> HashMap<String, BTreeSet<u32>> {
    let mut acc: HashMap<String, f32> = HashMap::new();
    let mut schedule: HashMap<String, BTreeSet<u32>> = HashMap::new();
    for gl in &layer_plan.global_layers {
        let mut seen: HashMap<&str, (f32, f32)> = HashMap::new();
        for region in &gl.active_regions {
            let oid = region.object_id.as_str();
            let target = region.resolved_config.support_layer_height_mm;
            let h = region.effective_layer_height;
            match seen.get(oid) {
                None => {
                    seen.insert(oid, (target, h));
                }
                Some(&(existing_target, _existing_h)) => {
                    debug_assert!(
                        (existing_target - target).abs() < f32::EPSILON,
                        "support_layer_height_mm disagreement among regions of \
                         object '{}' on layer {}; per-object invariant violated — \
                         see resolved_config.rs support_layer_height_mm doc",
                        oid,
                        gl.index
                    );
                }
            }
        }
        for (oid, (target, h)) in seen {
            let a = acc.entry(oid.to_string()).or_insert(0.0);
            *a += h;
            if target == 0.0 || *a >= target {
                schedule
                    .entry(oid.to_string())
                    .or_default()
                    .insert(gl.index);
                *a = 0.0;
            }
        }
    }
    schedule
}

/// Execute the built-in `PrePass::SupportGeometry` stage.
pub fn execute_support_geometry(
    layer_plan: &LayerPlanIR,
    slice_vec: &[SliceIR],
) -> Result<SupportGeometryIR, SupportGeometryBuiltinError> {
    let resolved_config = layer_plan
        .global_layers
        .iter()
        .flat_map(|layer| &layer.active_regions)
        .next()
        .map(|region| &region.resolved_config);
    let (support_layer_height_mm, support_top_z_distance) = resolved_config
        .map(|config| {
            (
                config.support_layer_height_mm,
                config.support_top_z_distance,
            )
        })
        .unwrap_or_else(|| {
            let config = ResolvedConfig::default();
            (
                config.support_layer_height_mm,
                config.support_top_z_distance,
            )
        });

    let emit_schedule = build_emit_schedule(layer_plan);

    let mut entries: HashMap<SupportGeometryKey, Vec<ExPolygon>> = HashMap::new();

    for global_layer in &layer_plan.global_layers {
        for region in &global_layer.active_regions {
            let oid = &region.object_id;

            let should_emit = emit_schedule
                .get(oid)
                .map_or(false, |s| s.contains(&global_layer.index));

            if should_emit {
                // Group the committed source polygons by their exact ordered
                // `variant_chain` so two sources that share
                // `(layer, object_id, region_id)` but differ only by chain
                // stay distinct. A plan region with no committed source slice
                // carries the exact empty chain (never a wildcard/sentinel).
                let source_geometry = collect_source_geometry_at_z(
                    slice_vec,
                    layer_plan,
                    oid,
                    region.region_id,
                    global_layer.z,
                );

                if source_geometry.is_empty() {
                    let key = SupportGeometryKey {
                        global_support_layer_index: global_layer.index,
                        object_id: oid.clone(),
                        region_id: region.region_id,
                        variant_chain: Vec::new(),
                    };
                    entries.entry(key).or_default();
                } else {
                    for (variant_chain, polygons) in source_geometry {
                        let key = SupportGeometryKey {
                            global_support_layer_index: global_layer.index,
                            object_id: oid.clone(),
                            region_id: region.region_id,
                            variant_chain,
                        };
                        entries.entry(key).or_default().extend(polygons);
                    }
                }
            }
        }
    }

    add_intermediate_model_layers(&mut entries, layer_plan, slice_vec, support_top_z_distance);

    Ok(SupportGeometryIR {
        support_layer_height_mm,
        support_top_z_distance,
        entries,
        ..Default::default()
    })
}

/// Group the committed source polygons at a given Z by the exact ordered
/// `variant_chain` of the `SlicedRegion` each polygon came from, for a
/// specific `(object_id, region_id)`.
///
/// Returns one `(variant_chain, polygons)` pair per distinct `variant_chain`
/// present at `z`, in first-seen order. Chains are compared for exact ordered
/// equality — never sorted, digested, or normalized. A genuinely chain-less
/// source yields an empty chain, which is an exact identity, never a wildcard.
fn collect_source_geometry_at_z(
    slice_vec: &[SliceIR],
    layer_plan: &LayerPlanIR,
    object_id: &ObjectId,
    region_id: RegionId,
    z: f32,
) -> Vec<(Vec<(String, PaintValue)>, Vec<ExPolygon>)> {
    if slice_vec.is_empty() || layer_plan.global_layers.is_empty() {
        return Vec::new();
    }
    let eps = 1e-6_f32;
    let pos = layer_plan.global_layers.binary_search_by(|gl| {
        if gl.z < z - eps {
            std::cmp::Ordering::Less
        } else if gl.z > z + eps {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    let idx = match pos {
        Ok(i) => i,
        Err(i) => {
            if i >= slice_vec.len() {
                return Vec::new();
            }
            i
        }
    };
    extract_region_source_geometry(&slice_vec[idx], object_id, region_id)
}

/// Pull the polygons for a specific `(object_id, region_id)` out of a single
/// committed `SliceIR`, grouped by the exact ordered `variant_chain` of their
/// source `SlicedRegion`.
fn extract_region_source_geometry(
    slice: &SliceIR,
    object_id: &ObjectId,
    region_id: RegionId,
) -> Vec<(Vec<(String, PaintValue)>, Vec<ExPolygon>)> {
    let mut grouped: Vec<(Vec<(String, PaintValue)>, Vec<ExPolygon>)> = Vec::new();
    for region in slice
        .regions
        .iter()
        .filter(|r| &r.object_id == object_id && r.region_id == region_id)
    {
        match grouped
            .iter_mut()
            .find(|(chain, _)| chain == &region.variant_chain)
        {
            Some((_, polygons)) => polygons.extend(region.polygons.iter().cloned()),
            None => grouped.push((region.variant_chain.clone(), region.polygons.clone())),
        }
    }
    grouped
}

/// Add intermediate model-resolution layers within `distance_mm` of column tops.
fn add_intermediate_model_layers(
    entries: &mut HashMap<SupportGeometryKey, Vec<ExPolygon>>,
    layer_plan: &LayerPlanIR,
    slice_vec: &[SliceIR],
    distance_mm: f32,
) {
    let mut column_tops: HashMap<String, f32> = HashMap::new();
    for layer in layer_plan.global_layers.iter().rev() {
        for region in &layer.active_regions {
            let current_top = column_tops.get(&region.object_id).copied().unwrap_or(0.0);
            if layer.z > current_top {
                column_tops.insert(region.object_id.clone(), layer.z);
            }
        }
    }

    let sentinel = u32::MAX;
    for layer in &layer_plan.global_layers {
        for (object_id, &top_z) in &column_tops {
            if (layer.z - top_z).abs() > distance_mm {
                continue;
            }
            for active in layer
                .active_regions
                .iter()
                .filter(|r| &r.object_id == object_id)
            {
                // The intentional `u32::MAX` intermediate sentinel is
                // preserved, and each source chain keeps its own sentinel
                // entry so chain-distinct sources never fold together.
                let source_geometry = collect_source_geometry_at_z(
                    slice_vec,
                    layer_plan,
                    object_id,
                    active.region_id,
                    layer.z,
                );
                if source_geometry.is_empty() {
                    let key = SupportGeometryKey {
                        global_support_layer_index: sentinel,
                        object_id: object_id.clone(),
                        region_id: active.region_id,
                        variant_chain: Vec::new(),
                    };
                    entries.entry(key).or_default();
                } else {
                    for (variant_chain, polygons) in source_geometry {
                        let key = SupportGeometryKey {
                            global_support_layer_index: sentinel,
                            object_id: object_id.clone(),
                            region_id: active.region_id,
                            variant_chain,
                        };
                        entries.entry(key).or_default().extend(polygons);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! `collect_source_geometry_at_z`'s bracket semantics.
    //!
    //! Both production callers pass a `global_layer.z` taken from the same
    //! `LayerPlanIR`, so they only ever hit the exact-match arm. These tests
    //! pin the unaligned arms directly: a Z between two planes resolves to the
    //! upper plane's slice, and a Z above the last plane resolves to nothing.
    use super::collect_source_geometry_at_z;
    use slicer_ir::{ExPolygon, GlobalLayer, LayerPlanIR, Point2, Polygon, SliceIR, SlicedRegion};

    const OBJECT: &str = "obj";
    const REGION: u64 = 0;

    /// A one-point marker polygon whose X coordinate identifies its layer.
    fn marker(layer_index: u32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![Point2::from_mm(layer_index as f32, 0.0)],
            },
            holes: Vec::new(),
        }
    }

    fn fixture() -> (Vec<SliceIR>, LayerPlanIR) {
        let zs = [0.2_f32, 0.4, 0.6];
        let slices = zs
            .iter()
            .enumerate()
            .map(|(index, &z)| SliceIR {
                global_layer_index: index as u32,
                z,
                regions: vec![SlicedRegion {
                    object_id: OBJECT.to_string(),
                    region_id: REGION,
                    polygons: vec![marker(index as u32)],
                    ..SlicedRegion::default()
                }],
                ..SliceIR::default()
            })
            .collect();
        let plan = LayerPlanIR {
            global_layers: zs
                .iter()
                .enumerate()
                .map(|(index, &z)| GlobalLayer {
                    index: index as u32,
                    z,
                    ..GlobalLayer::default()
                })
                .collect(),
            ..LayerPlanIR::default()
        };
        (slices, plan)
    }

    fn polygons_at(z: f32) -> Vec<ExPolygon> {
        let (slices, plan) = fixture();
        collect_source_geometry_at_z(&slices, &plan, &OBJECT.to_string(), REGION, z)
            .into_iter()
            .flat_map(|(_, polygons)| polygons)
            .collect()
    }

    #[test]
    fn aligned_z_returns_its_own_layer() {
        assert_eq!(polygons_at(0.4), vec![marker(1)]);
    }

    #[test]
    fn unaligned_z_returns_the_upper_bracket_layer() {
        // 0.3 sits between planes 0 (0.2) and 1 (0.4): the upper plane wins,
        // not the lower one and not an empty result.
        assert_eq!(polygons_at(0.3), vec![marker(1)]);
        // Below the first plane the first plane is the upper bracket.
        assert_eq!(polygons_at(0.1), vec![marker(0)]);
    }

    #[test]
    fn z_above_the_last_plane_returns_nothing() {
        assert!(polygons_at(0.7).is_empty());
    }
}
