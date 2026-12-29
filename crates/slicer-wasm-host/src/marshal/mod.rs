pub mod accumulators;
pub mod in_;
pub mod leaf;
pub mod native;
/// Origin tracking for WIT output buckets — [`OriginId`], [`OriginBucket`], and [`MarshalError`].
pub mod origin;
pub mod out;
pub mod prepared;
pub(crate) mod transport;

/// Axis-aligned bounding box in slice-space units (1 unit = 100 nm).
pub(crate) type Bbox = (i64, i64, i64, i64);

/// Bounding box (min_x, min_y, max_x, max_y) over every contour and hole
/// vertex. Returns `None` for an empty polygon set.
pub(crate) fn expolygons_bbox(polys: &[slicer_ir::ExPolygon]) -> Option<Bbox> {
    let mut acc: Option<Bbox> = None;
    for poly in polys {
        for pt in poly
            .contour
            .points
            .iter()
            .chain(poly.holes.iter().flat_map(|hole| hole.points.iter()))
        {
            acc = Some(match acc {
                None => (pt.x, pt.y, pt.x, pt.y),
                Some((min_x, min_y, max_x, max_y)) => (
                    min_x.min(pt.x),
                    min_y.min(pt.y),
                    max_x.max(pt.x),
                    max_y.max(pt.y),
                ),
            });
        }
    }
    acc
}

/// Cheap inclusive AABB-overlap prefilter; exact clipping remains at the call site.
pub(crate) fn bbox_overlaps(region_bbox: Bbox, poly: &slicer_ir::ExPolygon) -> bool {
    let Some(poly_bbox) = expolygons_bbox(std::slice::from_ref(poly)) else {
        return false;
    };
    let (r_min_x, r_min_y, r_max_x, r_max_y) = region_bbox;
    let (p_min_x, p_min_y, p_max_x, p_max_y) = poly_bbox;
    r_min_x <= p_max_x && p_min_x <= r_max_x && r_min_y <= p_max_y && p_min_y <= r_max_y
}

pub use accumulators::{
    AnchoredEventsCollected, GcodeCommandCollected, GcodeOutputCollected, InfillOutputCollected,
    PerimeterOutputCollected, SlicePostprocessCollected, SupportOutputCollected,
};
pub use in_::{
    harvest_seam_plan_ir_from, object_mesh_to_wit_mesh_object_view, perimeter_region_to_data,
    project_layer_plan_view, project_region_segmentation_view, project_support_geometry_view,
    sliced_region_to_data,
};
pub use leaf::{
    convert_extrusion_path, convert_extrusion_role, convert_layer_retract_mode,
    convert_paint_value, convert_point, convert_postpass_retract_mode, convert_wall_feature_flag,
    convert_wall_loop, convert_wall_loop_type, ir_to_wit_expolygon, ir_to_wit_expolygons,
    ir_to_wit_extrusion_path, ir_to_wit_extrusion_role, ir_to_wit_paint_layer_view,
    ir_to_wit_paint_semantic, ir_to_wit_paint_stroke_view, ir_to_wit_paint_value,
    ir_to_wit_paint_value_view, ir_to_wit_wall_feature_flag, ir_to_wit_wall_loop,
    ir_to_wit_wall_loop_type, validate_finite, wit_to_ir_expolygon, wit_to_ir_expolygons,
};
pub use origin::{MarshalError, OriginBucket, OriginId};
pub use prepared::{prepare_perimeter_source_regions, prepare_regions, prepare_slice_regions};
// harvest_*_from functions are pub(crate) in in_.rs and accessed directly by dispatch.rs
// via `use crate::marshal::in_::harvest_*_from` — not re-exported at the marshal:: level.
pub use out::{
    authored_coloring_granted, collect_postpass_output, convert_anchored_events,
    convert_infill_output, convert_perimeter_output, convert_support_output,
    convert_support_output_with_plan, empty_infill_replacement, infill_ir_to_prior_regions,
    merge_slice_postprocess_into, support_ir_to_prior_entries, validate_anchored_entity_geometry,
    AuthoredColoringContext, AUTHORED_COLORING_CLAIM,
};

/// Return the effective height for a global layer across all participating objects.
pub fn canonical_effective_layer_height(plan: &slicer_ir::LayerPlanIR, global_index: u32) -> f32 {
    plan.object_participation
        .values()
        .filter_map(|refs| {
            refs.iter()
                .find(|reference| reference.global_layer_index == global_index)
                .map(|reference| reference.effective_layer_height)
        })
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(0.2)
}

/// Reconstruct the wall-owning base geometry presented to perimeter modules.
///
/// The blackboard slice partitions modifier footprints into wall-less sibling
/// regions for prepass consumers. Perimeter generators must still see one
/// unsplit outline on the base region and no modifier sibling, preserving
/// ADR-0030's "modifier splits fill, not perimeters" contract.
///
/// Every fill mask is restored, not just `polygons`: a perimeter guest
/// running `only_one_wall_top` walls `top_solid_fill` separately from the
/// rest of the outline, so a `top_solid_fill` carved along the modifier
/// footprint put a wall seam along the modifier edge on exactly the shell
/// layers (SchemaBridgeMap ticket 19, R2).
pub(crate) fn perimeter_source_regions(slice: &slicer_ir::SliceIR) -> Vec<slicer_ir::SlicedRegion> {
    let mut regions: Vec<_> = slice
        .regions
        .iter()
        .filter(|region| {
            region.region_id != slicer_ir::MODIFIER_FOOTPRINT_REGION_ID
                && !slicer_ir::is_modifier_namespace_id(region.region_id)
        })
        .cloned()
        .collect();
    for sub_region in slice
        .regions
        .iter()
        .filter(|region| slicer_ir::is_modifier_namespace_id(region.region_id))
    {
        let base_region_id = slicer_ir::modifier_base_region_id(sub_region.region_id)
            .expect("filtered to modifier namespace ids");
        if let Some(base) = regions.iter_mut().find(|region| {
            region.object_id == sub_region.object_id
                && region.region_id == base_region_id
                && region.variant_chain == sub_region.variant_chain
        }) {
            macro_rules! restore {
                ($field:ident) => {
                    if !sub_region.$field.is_empty() {
                        base.$field =
                            slicer_core::polygon_ops::union(&base.$field, &sub_region.$field);
                    }
                };
            }
            restore!(polygons);
            restore!(infill_areas);
            restore!(bridge_areas);
            restore!(bottom_solid_fill);
            restore!(top_solid_fill);
            restore!(sparse_infill_area);
            restore!(combined_sparse_infill_areas);
            restore!(sparse_infill_void_areas);
            restore!(internal_solid_fill);
            // Internal-bridge polygons carry an index-aligned angle each, so
            // they are concatenated, never unioned: a union would merge
            // polygons and break the polygon/angle pairing.
            if !sub_region.internal_bridge_areas.is_empty() {
                if !(base.internal_bridge_angles_deg.is_empty()
                    && sub_region.internal_bridge_angles_deg.is_empty())
                {
                    base.internal_bridge_angles_deg = (0..base.internal_bridge_areas.len())
                        .map(|index| base.internal_bridge_angle_deg(index))
                        .chain(
                            (0..sub_region.internal_bridge_areas.len())
                                .map(|index| sub_region.internal_bridge_angle_deg(index)),
                        )
                        .collect();
                }
                base.internal_bridge_areas
                    .extend(sub_region.internal_bridge_areas.iter().cloned());
            }
            restore!(raft_fill);
        }
    }
    regions
}

/// True when [`perimeter_source_regions`] returns `slice.regions` unchanged:
/// same regions, same order, byte-identical inputs.
///
/// The projection drops the modifier-footprint carrier and re-absorbs every
/// modifier child's fill masks into its base region. When neither is present it
/// is the identity on the region list, so the ordinary and perimeter-source
/// region projections derive from byte-identical inputs and a single derivation
/// can serve both — the sharing condition
/// `LayerArena::ensure_prepared_perimeter_source_regions` tests.
#[must_use]
pub fn perimeter_source_projection_is_identity(slice: &slicer_ir::SliceIR) -> bool {
    !slice.regions.iter().any(|region| {
        region.region_id == slicer_ir::MODIFIER_FOOTPRINT_REGION_ID
            || slicer_ir::is_modifier_namespace_id(region.region_id)
    })
}

/// Convert a native SDK support builder through the same host-side join used
/// for renderer output, preserving origin-based plan identity.
pub fn convert_native_support_output_with_plan(
    builder: &slicer_sdk::builders::SupportOutputBuilder,
    layer_index: u32,
    plan: &slicer_ir::SupportPlanIR,
) -> Result<slicer_ir::SupportIR, String> {
    let origin = |value: &Option<slicer_sdk::builders::RegionOrigin>| {
        value.as_ref().map(|value| OriginId {
            object_id: value.object_id.clone(),
            region_id: value.region_id,
            variant_chain: value.variant_chain.clone(),
        })
    };
    let collected = SupportOutputCollected {
        support_paths: builder
            .support_paths()
            .iter()
            .map(ir_to_wit_extrusion_path)
            .collect(),
        interface_paths: builder
            .interface_paths()
            .iter()
            .map(|(path, top)| (ir_to_wit_extrusion_path(path), *top))
            .collect(),
        raft_paths: builder
            .raft_paths()
            .iter()
            .map(ir_to_wit_extrusion_path)
            .collect(),
        support_path_origins: builder.support_path_origins().iter().map(origin).collect(),
        interface_path_origins: builder
            .interface_path_origins()
            .iter()
            .map(origin)
            .collect(),
        raft_path_origins: builder.raft_path_origins().iter().map(origin).collect(),
    };
    convert_support_output_with_plan(&collected, layer_index, Some(plan))
}

#[cfg(test)]
mod tests {
    use super::{
        bbox_overlaps, expolygons_bbox, perimeter_source_projection_is_identity,
        perimeter_source_regions,
    };
    use crate::marshal::prepared::{prepare_perimeter_source_regions, prepare_slice_regions};
    use slicer_ir::{ExPolygon, Point2, Polygon, SliceIR, SlicedRegion};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x0, y0),
                    Point2::from_mm(x1, y0),
                    Point2::from_mm(x1, y1),
                    Point2::from_mm(x0, y1),
                ],
            },
            holes: Vec::new(),
        }
    }

    fn area(polys: &[ExPolygon]) -> f64 {
        polys
            .iter()
            .map(|poly| {
                let points = &poly.contour.points;
                points
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let b = &points[(i + 1) % points.len()];
                        (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64)
                    })
                    .sum::<f64>()
                    .abs()
                    * 0.5
            })
            .sum()
    }

    /// Ticket 19 (R2): a perimeter guest running `only_one_wall_top` walls
    /// `top_solid_fill` on its own, so the base region handed to it must carry
    /// the modifier child's share of EVERY fill mask, not just `polygons` —
    /// otherwise a wall seam runs along the modifier edge on shell layers.
    #[test]
    fn perimeter_source_regions_restore_all_fill_masks_from_modifier_children() {
        let left = rect(0.0, 0.0, 5.0, 10.0);
        let right = rect(5.0, 0.0, 10.0, 10.0);
        let sub_id = slicer_ir::modifier_sub_region_id(3, "obj", &[right.clone()]);
        let slice = SliceIR {
            regions: vec![
                SlicedRegion {
                    object_id: "obj".into(),
                    region_id: 3,
                    polygons: vec![left.clone()],
                    infill_areas: vec![left.clone()],
                    top_solid_fill: vec![left.clone()],
                    internal_solid_fill: vec![left.clone()],
                    ..SlicedRegion::default()
                },
                SlicedRegion {
                    object_id: "obj".into(),
                    region_id: sub_id,
                    polygons: vec![right.clone()],
                    infill_areas: vec![right.clone()],
                    top_solid_fill: vec![right.clone()],
                    internal_solid_fill: vec![right.clone()],
                    ..SlicedRegion::default()
                },
            ],
            ..SliceIR::default()
        };
        let projected = perimeter_source_regions(&slice);
        assert_eq!(
            projected.len(),
            1,
            "modifier child must not be a perimeter donor"
        );
        let base = &projected[0];
        assert_eq!(base.region_id, 3);
        let whole = area(&[rect(0.0, 0.0, 10.0, 10.0)]);
        for (name, mask) in [
            ("polygons", &base.polygons),
            ("infill_areas", &base.infill_areas),
            ("top_solid_fill", &base.top_solid_fill),
            ("internal_solid_fill", &base.internal_solid_fill),
        ] {
            assert!(
                (area(mask) - whole).abs() < 1.0,
                "{name} must be restored to the unsplit outline; area {}",
                area(mask)
            );
        }
        assert!(base.bridge_areas.is_empty(), "empty masks stay empty");
    }

    fn plain_region(region_id: u64, x: f32) -> SlicedRegion {
        SlicedRegion {
            object_id: "obj".into(),
            region_id,
            polygons: vec![rect(x, 0.0, x + 5.0, 10.0)],
            infill_areas: vec![rect(x, 0.0, x + 5.0, 10.0)],
            ..SlicedRegion::default()
        }
    }

    /// Ticket 67's sharing condition is sound only because of this: with no
    /// footprint carrier and no modifier child the perimeter-source projection
    /// IS the ordinary region list, so both derivations consume byte-identical
    /// inputs and a single derivation serves both. A non-identity projection
    /// must fail the condition, or the arena would hand the ordinary derivation
    /// to a consumer that requires the wall-owning geometry.
    #[test]
    fn perimeter_source_projection_is_the_identity_iff_no_modifier_regions() {
        let plain = SliceIR {
            regions: vec![plain_region(3, 0.0), plain_region(4, 5.0)],
            ..SliceIR::default()
        };
        assert!(perimeter_source_projection_is_identity(&plain));
        assert_eq!(
            perimeter_source_regions(&plain),
            plain.regions,
            "probed identity: the projection must return the region list unchanged"
        );
        assert_eq!(
            prepare_slice_regions(&plain, None),
            prepare_perimeter_source_regions(&plain, None),
            "identical inputs imply identical derived data"
        );

        let restored = rect(5.0, 0.0, 10.0, 10.0);
        let with_child = SliceIR {
            regions: vec![
                plain_region(3, 0.0),
                SlicedRegion {
                    object_id: "obj".into(),
                    region_id: slicer_ir::modifier_sub_region_id(3, "obj", &[restored.clone()]),
                    polygons: vec![restored.clone()],
                    ..SlicedRegion::default()
                },
            ],
            ..SliceIR::default()
        };
        assert!(
            !perimeter_source_projection_is_identity(&with_child),
            "a modifier child makes the projections differ (the base is restored)"
        );
        assert_ne!(
            perimeter_source_regions(&with_child),
            with_child.regions,
            "probed divergence: a modifier child is not an ordinary donor"
        );

        let with_carrier = SliceIR {
            regions: vec![
                plain_region(3, 0.0),
                SlicedRegion {
                    object_id: "obj".into(),
                    region_id: slicer_ir::MODIFIER_FOOTPRINT_REGION_ID,
                    polygons: vec![restored],
                    ..SlicedRegion::default()
                },
            ],
            ..SliceIR::default()
        };
        assert!(
            !perimeter_source_projection_is_identity(&with_carrier),
            "a footprint carrier is dropped by the projection, so the lists differ"
        );
    }

    #[test]
    fn shared_bbox_covers_holes_and_preserves_inclusive_overlap() {
        let mut poly = rect(1.0, 2.0, 3.0, 4.0);
        poly.holes.push(Polygon {
            points: vec![Point2 { x: -5, y: 20_007 }, Point2 { x: 8, y: 20_009 }],
        });
        assert_eq!(expolygons_bbox(&[]), None);
        assert_eq!(
            expolygons_bbox(&[poly.clone()]),
            Some((-5, 20_000, 30_000, 40_000))
        );

        let touching = rect(3.0, 4.0, 5.0, 6.0);
        let disjoint = rect(4.0, 5.0, 6.0, 7.0);
        let region = expolygons_bbox(&[rect(1.0, 2.0, 3.0, 4.0)]).expect("region bbox");
        assert!(bbox_overlaps(region, &touching));
        assert!(!bbox_overlaps(region, &disjoint));
        assert!(!bbox_overlaps(
            region,
            &ExPolygon {
                contour: Polygon { points: Vec::new() },
                holes: Vec::new(),
            }
        ));
    }
}
