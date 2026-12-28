// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintObjectSlice.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Conical overhang slice-transform kernel (`PrintObject::apply_conical_overhang`).
//!
//! Pure, ungated kernel shared by the `com.core.conical-overhang` core WASM
//! module and native/integrated transports. It compiles for
//! `wasm32-unknown-unknown` without the `host-algos` feature.
//!
//! Canonical reference: `PrintObject::apply_conical_overhang`
//! (`PrintObjectSlice.cpp`). The transform runs top-down over one object's
//! layer stack:
//!
//! 1. Merge the upper layer and the current layer across all regions.
//! 2. When `make_overhang_printable_hole_size > 0`, cut any small covered hole
//!    (area strictly below the configured mm² bound) out of the upper merge so
//!    the base layer keeps it.
//! 3. Inset the upper merge by `-tan(angle) * layer_height` (a negative offset
//!    shrinks the top cross-section into the printable slope).
//! 4. For every region whose matching upper region is enabled, intersect the
//!    inset upper merge with that upper region, drop islands already fully
//!    covered by the current layer, union the remainder into the current
//!    region and subtract it from every sibling region on the layer so regions
//!    stay disjoint.
//!
//! Coordinates are the workspace integer grid (`1 unit = 100 nm`,
//! `slicer_ir::UNITS_PER_MM`); `hole_size_mm2` is square millimetres and is
//! scaled twice, matching canonical `scale_(scale_(max_hole_area))`.

use std::f64::consts::PI;

use slicer_ir::{ExPolygon, RegionKey, UNITS_PER_MM};

use crate::polygon_ops::{
    difference_ex, expolygon_area, intersection_ex, offset_with_miter_limit, union, union_ex, xor,
    OffsetJoinType, ORCA_DEFAULT_MITER_LIMIT,
};

/// One sliced region of one object on one layer, as seen by the kernel.
#[derive(Debug, Clone, PartialEq)]
pub struct ConicalOverhangRegion {
    /// Exact region identity (layer, object, region and ordered variant chain).
    pub key: RegionKey,
    /// Committed region polygons in IR coordinates.
    pub polygons: Vec<ExPolygon>,
    /// `make_overhang_printable` resolved for this region's object.
    pub enabled: bool,
}

/// One layer of a single object's slice stack.
#[derive(Debug, Clone, PartialEq)]
pub struct ConicalOverhangLayer {
    /// Global layer index this layer was sliced from.
    pub global_layer_index: u32,
    /// Regions on this layer, in canonical region ordering.
    pub regions: Vec<ConicalOverhangRegion>,
}

/// Scalar parameters of `PrintObject::apply_conical_overhang`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConicalOverhangParams {
    /// `make_overhang_printable_angle`, in degrees. Exact `90.0` is a no-op.
    pub angle_deg: f64,
    /// Layer thickness in millimetres (`layer_height`).
    pub layer_height_mm: f32,
    /// `make_overhang_printable_hole_size`, in square millimetres.
    pub hole_size_mm2: f64,
}

/// One changed region emitted by [`apply_conical_overhang`].
#[derive(Debug, Clone, PartialEq)]
pub struct ConicalOverhangUpdate {
    /// Exact region identity the new polygons belong to.
    pub key: RegionKey,
    /// Replacement polygons for the region.
    pub polygons: Vec<ExPolygon>,
}

/// Apply canonical conical-overhang slice propagation to one object's layers.
///
/// `layers` must be ordered bottom-to-top by `global_layer_index` and contain
/// only the regions of one object. Returns one update per region whose final
/// polygons differ from its input polygons; regions are left untouched and
/// omitted when disabled, already covered, or unchanged.
#[must_use]
pub fn apply_conical_overhang(
    layers: &[ConicalOverhangLayer],
    params: &ConicalOverhangParams,
) -> Vec<ConicalOverhangUpdate> {
    if layers.is_empty() {
        return Vec::new();
    }
    if params.angle_deg == 90.0 {
        return Vec::new();
    }

    let angle_radians = params.angle_deg * PI / 180.0;
    let tan_angle = angle_radians.tan();
    let max_hole_area_mm2 = params.hole_size_mm2;
    let max_dist_mm = tan_angle * f64::from(params.layer_height_mm);
    let scaled_max_dist = -max_dist_mm as f32;
    let scaled_max_hole_area_units2 = max_hole_area_mm2 * UNITS_PER_MM * UNITS_PER_MM;

    let mut working: Vec<Vec<Vec<ExPolygon>>> = layers
        .iter()
        .map(|layer| {
            layer
                .regions
                .iter()
                .map(|region| region.polygons.clone())
                .collect()
        })
        .collect();

    // Canonical `for (auto i = m_layers.rbegin() + 1; i != m_layers.rend(); ++i)`:
    // process each layer top-down, growing it from the layer above it.
    for upper_idx in (1..layers.len()).rev() {
        let lower_idx = upper_idx - 1;
        let lower = &layers[lower_idx];
        let upper = &layers[upper_idx];

        // `if (upper_layer->empty()) continue;`
        let upper_has_geometry = working[upper_idx]
            .iter()
            .any(|polygons| !polygons.is_empty());
        if !upper_has_geometry {
            continue;
        }

        // Skip if entire layer has this disabled: every region is empty or
        // has `make_overhang_printable == false`.
        let lower_active = lower
            .regions
            .iter()
            .enumerate()
            .any(|(index, region)| !working[lower_idx][index].is_empty() && region.enabled);
        if !lower_active {
            continue;
        }

        let upper_merged: Vec<ExPolygon> = working[upper_idx]
            .iter()
            .flat_map(|polygons| polygons.iter().cloned())
            .collect();
        let mut upper_poly = union_ex(&upper_merged);

        let current_merged: Vec<ExPolygon> = working[lower_idx]
            .iter()
            .flat_map(|polygons| polygons.iter().cloned())
            .collect();
        let current_poly = union_ex(&current_merged);

        // Avoid closing up of recessed holes in the base of a model.
        if scaled_max_hole_area_units2 > 0.0 {
            for layer_polygon in &current_poly {
                for hole in &layer_polygon.holes {
                    let hole_poly = ExPolygon {
                        contour: hole.clone(),
                        holes: Vec::new(),
                    };
                    if expolygon_area(&hole_poly).abs() < scaled_max_hole_area_units2 {
                        let hole_with_above = intersection_ex(&upper_poly, &[hole_poly.clone()]);
                        if !hole_with_above.is_empty() {
                            let hole_difference = xor(&hole_with_above, &[hole_poly.clone()]);
                            if hole_difference.is_empty() {
                                upper_poly = difference_ex(&upper_poly, &[hole_poly]);
                            }
                        }
                    }
                }
            }
        }

        // Negative offset = inset the upper layer into the printable slope.
        // Canonical `offset_ex(upper_poly, -scale_(max_dist), jtMiter, 3.0)`.
        let upper_inset = offset_with_miter_limit(
            &upper_poly,
            scaled_max_dist,
            OffsetJoinType::Miter,
            ORCA_DEFAULT_MITER_LIMIT as f32,
            0.0,
        );

        for region_index in 0..lower.regions.len() {
            let Some(matching_upper_index) =
                matching_upper_region_index(&upper.regions, &lower.regions[region_index].key)
            else {
                continue;
            };
            if !upper.regions[matching_upper_index].enabled {
                continue;
            }

            let p = union_ex(&intersection_ex(
                &working[upper_idx][matching_upper_index],
                &upper_inset,
            ));
            // Drop islands already fully covered by the current layer.
            let p: Vec<ExPolygon> = p
                .into_iter()
                .filter(|island| {
                    !difference_ex(std::slice::from_ref(island), &current_poly).is_empty()
                })
                .collect();
            if p.is_empty() {
                continue;
            }

            // Union the uncovered growth into the matching region.
            working[lower_idx][region_index] = union(&working[lower_idx][region_index], &p);

            // Subtract it from every sibling region on this layer.
            for other in 0..lower.regions.len() {
                if other == region_index {
                    continue;
                }
                working[lower_idx][other] = difference_ex(&working[lower_idx][other], &p);
            }
        }
    }

    let mut updates = Vec::new();
    for (layer_idx, layer) in layers.iter().enumerate() {
        for (region_idx, region) in layer.regions.iter().enumerate() {
            if working[layer_idx][region_idx] != region.polygons {
                updates.push(ConicalOverhangUpdate {
                    key: region.key.clone(),
                    polygons: working[layer_idx][region_idx].clone(),
                });
            }
        }
    }
    updates
}

/// Find the region on the upper layer with the same object/region identity and
/// ordered paint-variant chain as `key` (layer index is layer-local).
fn matching_upper_region_index(
    upper_regions: &[ConicalOverhangRegion],
    key: &RegionKey,
) -> Option<usize> {
    upper_regions.iter().position(|region| {
        region.key.object_id == key.object_id
            && region.key.region_id == key.region_id
            && region.key.variant_chain == key.variant_chain
    })
}
