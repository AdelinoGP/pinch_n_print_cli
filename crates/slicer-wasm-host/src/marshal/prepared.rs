//! Pure preparation of host-neutral per-region data.
//!
//! This lives beside the existing transport adapters because it uses the same
//! polygon kernel and SDK view semantics. `slicer-runtime` already depends on
//! this crate (ADR-0005), while the reverse dependency is forbidden. Step C
//! can make the adapters consume these records; this step intentionally leaves
//! their transport behavior unchanged.

use slicer_ir::{ExPolygon, PreparedRegionData, QuartileBand, SliceIR, SlicedRegion};

use super::{bbox_overlaps, expolygons_bbox};

/// Prepare derived data for regions in the same order as `regions`.
#[must_use]
pub fn prepare_regions(
    regions: &[SlicedRegion],
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
    global_layer_index: u32,
) -> Vec<PreparedRegionData> {
    let result = regions
        .iter()
        .map(|region| {
            let view = slicer_sdk::views::SliceRegionView::from_ir(region, 0.0, Vec::new());
            let needs_support = view.derive_needs_support(surface_classification);
            let surface_group = region.nonplanar_surface.and_then(|surface_group_id| {
                surface_classification
                    .and_then(|classification| classification.per_object.get(&region.object_id))
                    .and_then(|object| {
                        object
                            .surface_groups
                            .iter()
                            .find(|group| group.id == surface_group_id)
                    })
                    .cloned()
            });

            let region_bbox = expolygons_bbox(&region.polygons);
            let overhang_quartile_polygons = surface_classification
                .and_then(|classification| {
                    classification
                        .overhang_quartile_polygons
                        .get(&region.object_id)
                        .and_then(|by_layer| by_layer.get(&global_layer_index))
                })
                .map(|bands| {
                    bands
                        .iter()
                        .filter_map(|band| {
                            let prefiltered: Vec<ExPolygon> = band
                                .polygons
                                .iter()
                                .filter(|polygon| {
                                    region_bbox.is_some_and(|bbox| bbox_overlaps(bbox, polygon))
                                })
                                .cloned()
                                .collect();
                            if prefiltered.is_empty() {
                                return None;
                            }
                            let polygons = slicer_core::polygon_ops::intersection_ex(
                                &prefiltered,
                                &region.polygons,
                            );
                            (!polygons.is_empty()).then_some(QuartileBand {
                                quartile: band.quartile,
                                polygons,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let overhang_areas = surface_classification
                .and_then(|classification| {
                    classification
                        .overhang_areas
                        .get(&region.object_id)
                        .and_then(|by_layer| by_layer.get(&global_layer_index))
                })
                .map(|areas| {
                    let prefiltered: Vec<ExPolygon> = areas
                        .iter()
                        .filter(|polygon| {
                            region_bbox.is_some_and(|bbox| bbox_overlaps(bbox, polygon))
                        })
                        .cloned()
                        .collect();
                    if prefiltered.is_empty() {
                        Vec::new()
                    } else {
                        slicer_core::polygon_ops::intersection_ex(&prefiltered, &region.polygons)
                    }
                })
                .unwrap_or_default();
            let prev_layer_boundary = surface_classification
                .and_then(|classification| {
                    classification
                        .prev_layer_boundaries
                        .get(&region.object_id)
                        .and_then(|by_layer| by_layer.get(&global_layer_index))
                })
                .cloned()
                .unwrap_or_default();
            let overhang_band_width_mm = surface_classification
                .map(|classification| classification.overhang_band_width_mm)
                .unwrap_or(0.0);

            PreparedRegionData {
                needs_support,
                surface_group,
                overhang_quartile_polygons,
                overhang_areas,
                overhang_band_width_mm,
                prev_layer_boundary,
            }
        })
        .collect();
    result
}

/// Prepare the ordinary regions stored directly on a slice.
#[must_use]
pub fn prepare_slice_regions(
    slice: &SliceIR,
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
) -> Vec<PreparedRegionData> {
    prepare_regions(
        &slice.regions,
        surface_classification,
        slice.global_layer_index,
    )
}

/// Reconstruct wall-owning regions and prepare their derived values.
#[must_use]
pub fn prepare_perimeter_source_regions(
    slice: &SliceIR,
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
) -> Vec<PreparedRegionData> {
    let regions = super::perimeter_source_regions(slice);
    prepare_regions(&regions, surface_classification, slice.global_layer_index)
}
