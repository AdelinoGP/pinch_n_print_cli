//! Pure IR→WIT projection functions (marshal-in surface).
//!
//! AC-2: This file is engine-free — no component-model store, resource table,
//! or resource handle types may appear here.  Functions take IR refs or
//! WIT-typed vecs and return WIT data structs / host backing-data structs.
//!
//! Moved from `host.rs` (packet 113, Step 7 / ADR-0021).

use super::{bbox_overlaps, expolygons_bbox};
use crate::host::{
    self, ir_to_wit_expolygons, ir_to_wit_paint_layer_view, ir_to_wit_paint_semantic,
    ir_to_wit_paint_value, ir_to_wit_wall_loop, PerimeterRegionData, Point3,
    SegmentAnnotationsEntry, SegmentAnnotationsPolygon, SliceRegionData,
};

// ── Prepass projection helpers ───────────────────────────────────────────────

/// Convert a slicer-ir `ObjectMesh` to a WIT `MeshObjectView` for prepass modules.
///
/// Extracts mesh geometry and paint data from an `ObjectMesh` and produces a
/// read-only WIT view suitable for passing to prepass modules.
pub fn object_mesh_to_wit_mesh_object_view(
    mesh: &slicer_ir::ObjectMesh,
) -> host::prepass::MeshObjectView {
    let vertices: Vec<host::prepass::Point3> = mesh
        .mesh
        .vertices
        .iter()
        .map(|v| host::prepass::Point3 {
            x: v.x,
            y: v.y,
            z: v.z,
        })
        .collect();

    // Convert indexed triangles to list of tuples
    let triangles: Vec<(u32, u32, u32)> = mesh
        .mesh
        .indices
        .chunks(3)
        .map(|chunk| (chunk[0], chunk[1], chunk[2]))
        .collect();

    // Convert paint layers if present
    let paint_layers: Vec<host::prepass::PaintLayerView> =
        if let Some(ref paint_data) = mesh.paint_data {
            paint_data
                .layers
                .iter()
                .map(ir_to_wit_paint_layer_view)
                .collect()
        } else {
            Vec::new()
        };

    host::prepass::MeshObjectView {
        object_id: mesh.id.clone(),
        vertices,
        triangles,
        paint_layers,
    }
}

/// Project `LayerPlanIR` into a deterministic WIT `LayerPlanView`.
///
/// Layers are sorted by `global_layer_index ASC`. The effective layer height
/// per global layer is the maximum across all objects at that layer index
/// (from `object_participation`).
pub fn project_layer_plan_view(
    layer_plan_ir: &slicer_ir::LayerPlanIR,
) -> host::prepass::LayerPlanView {
    let mut entries: Vec<host::prepass::LayerPlanViewEntry> = layer_plan_ir
        .global_layers
        .iter()
        .map(|gl| {
            let effective_layer_height =
                crate::marshal::canonical_effective_layer_height(layer_plan_ir, gl.index);
            host::prepass::LayerPlanViewEntry {
                global_layer_index: gl.index,
                z: gl.z,
                effective_layer_height,
            }
        })
        .collect();
    // Already sorted by index since global_layers is ordered, but sort to be safe.
    entries.sort_by_key(|a| a.global_layer_index);
    host::prepass::LayerPlanView { layers: entries }
}

/// Project active SliceIR regions into the seam planner's whole-print input.
///
/// Only regions with a non-empty supplied boundary are forwarded, and every
/// admitted region is keyed by the chain-less identity triple
/// `(layer, object, region_id)` — never the slice's paint chain. Live
/// `PerimeterIR` regions carry an empty chain and the host seam lookups key
/// off that triple, so a painted region (a relabel of its base region) shares
/// its base seam; painted variants of one base region collapse to a single
/// deterministic entry via the planner's sorted same-key skip. This projection
/// is geometry-only, and the planner emits a deterministic fallback position
/// for a candidate-less region, so the host lookup finds its entry.
pub fn project_seam_planning_view(
    slices: &[slicer_ir::SliceIR],
    layer_plan: Option<&slicer_ir::LayerPlanIR>,
    _region_map: Option<&slicer_ir::RegionMapIR>,
    config_view: &slicer_ir::ConfigView,
) -> host::SeamPlanningViewData {
    let scoring_width = match config_view.get("seam_scoring_width") {
        Some(slicer_ir::ConfigValue::Float(value)) => *value as f32,
        Some(slicer_ir::ConfigValue::Int(value)) => *value as f32,
        _ => 0.4,
    };
    let scoring_width = if scoring_width.is_finite() && scoring_width > 0.0 {
        scoring_width
    } else {
        0.4
    };

    let mut ordered_slices: Vec<&slicer_ir::SliceIR> = slices.iter().collect();
    ordered_slices.sort_by_key(|slice| slice.global_layer_index);

    let mut regions = Vec::new();
    for slice in ordered_slices {
        if layer_plan.is_some_and(|plan| {
            !plan
                .global_layers
                .iter()
                .any(|layer| layer.index == slice.global_layer_index)
        }) {
            continue;
        }

        let mut sliced_regions: Vec<&slicer_ir::SlicedRegion> = slice.regions.iter().collect();
        sliced_regions.sort_by(|left, right| {
            left.object_id
                .cmp(&right.object_id)
                .then(left.region_id.cmp(&right.region_id))
                .then(left.variant_chain.cmp(&right.variant_chain))
        });

        for region in sliced_regions {
            if region.object_id.is_empty() || region.polygons.is_empty() {
                continue;
            }
            // The entry identity is the FULL `(layer, object, region_id,
            // variant_chain)` key. Seam-plan lookup (`resolve_seam_for_perimeter_region`
            // / `backfill_resolved_seam`) is exact-identity only: a painted
            // region whose chain has no exact plan entry degrades to local seam
            // selection rather than borrowing another variant's plan.
            let variant_chain: &[(String, slicer_ir::PaintValue)] = &region.variant_chain;

            let mut segment_annotations: Vec<_> = region.segment_annotations.iter().collect();
            segment_annotations.sort_by(|left, right| left.0.cmp(right.0));
            let segment_annotations = segment_annotations
                .into_iter()
                .map(|(semantic, polygons)| host::SegmentAnnotationsEntry {
                    semantic: ir_to_wit_paint_semantic(semantic),
                    polygons: polygons
                        .iter()
                        .map(|values| host::SegmentAnnotationsPolygon {
                            values: values
                                .iter()
                                .map(|value| value.as_ref().map(ir_to_wit_paint_value))
                                .collect(),
                        })
                        .collect(),
                })
                .collect();

            regions.push(host::prepass::SeamPlanningRegionInput {
                global_layer_index: slice.global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id.to_string(),
                variant_chain: variant_chain
                    .iter()
                    .map(|(semantic, value)| (semantic.clone(), ir_to_wit_paint_value(value)))
                    .collect(),
                z: slice.z,
                height: region.effective_layer_height,
                ex_polygons: ir_to_wit_expolygons(&region.polygons),
                segment_annotations,
                scoring_width,
            });
        }
    }

    host::SeamPlanningViewData { regions }
}

/// Whole-print region order shared by both slice-mutator legs: ascending
/// `global_layer_index`, then `(object_id, region_id, variant_chain)` within a
/// layer. The WASM projection ([`project_slice_postprocess_view`]) and the
/// native request (`marshal::native::build_native_prepass_request`) both walk
/// this order, so the two legs present an identical list.
pub(crate) fn slice_postprocess_region_order(
    slices: &[slicer_ir::SliceIR],
) -> Vec<(&slicer_ir::SliceIR, &slicer_ir::SlicedRegion)> {
    let mut ordered_slices: Vec<&slicer_ir::SliceIR> = slices.iter().collect();
    ordered_slices.sort_by_key(|slice| slice.global_layer_index);
    let mut out = Vec::new();
    for slice in ordered_slices {
        let mut regions: Vec<&slicer_ir::SlicedRegion> = slice.regions.iter().collect();
        regions.sort_by(|left, right| {
            left.object_id
                .cmp(&right.object_id)
                .then(left.region_id.cmp(&right.region_id))
                .then(left.variant_chain.cmp(&right.variant_chain))
        });
        out.extend(regions.into_iter().map(|region| (slice, region)));
    }
    out
}

/// Project per-region resolved config for the `slice-postprocess-view`
/// (packet 43, D1): one entry per committed source `RegionKey`, resolved
/// through `RegionMapIR::config_for` at the map-space address and filtered to
/// the invoking module's declared config keys (`project_declared_config_view`).
///
/// Unknown region keys (or a missing region map entry) are simply absent, so a
/// lookup never falls back to another region's config.
pub fn project_slice_postprocess_region_configs(
    slices: &[slicer_ir::SliceIR],
    region_map: Option<&slicer_ir::RegionMapIR>,
    declared_keys: &[String],
) -> std::collections::BTreeMap<slicer_ir::RegionKey, slicer_ir::ConfigView> {
    let mut configs = std::collections::BTreeMap::new();
    let Some(map) = region_map else {
        return configs;
    };
    for (slice, region) in slice_postprocess_region_order(slices) {
        let map_key =
            crate::selection::region_map_key_for_sliced_region(slice.global_layer_index, region);
        if !map.entries.contains_key(&map_key) {
            continue;
        }
        let source_key = slicer_ir::RegionKey {
            global_layer_index: slice.global_layer_index,
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            variant_chain: region.variant_chain.clone(),
        };
        let projected = slicer_scheduler::execution_plan::project_declared_config_view(
            map.config_for(&map_key),
            declared_keys.iter().map(String::as_str),
        );
        configs.insert(source_key, projected);
    }
    configs
}

/// Project the whole committed `SliceIR` into the `slice-postprocess-view`
/// for `PrePass::SliceTransform` / `PrePass::SlicePostProcess` (packet 60,
/// D6): every layer and every region, with `z`, `polygons`, `infill_areas`
/// and `uncompensated_polygons`, plus the per-region config map (packet 43, D1).
pub fn project_slice_postprocess_view(
    slices: &[slicer_ir::SliceIR],
    region_map: Option<&slicer_ir::RegionMapIR>,
    declared_keys: &[String],
) -> host::SlicePostprocessViewData {
    let regions = slice_postprocess_region_order(slices)
        .into_iter()
        .map(
            |(slice, region)| host::prepass_slice_postprocess::SliceRegion {
                global_layer_index: slice.global_layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id.to_string(),
                variant_chain: region
                    .variant_chain
                    .iter()
                    .map(|(semantic, value)| (semantic.clone(), ir_to_wit_paint_value(value)))
                    .collect(),
                z: slice.z,
                polygons: ir_to_wit_expolygons(&region.polygons),
                infill_areas: ir_to_wit_expolygons(&region.infill_areas),
                uncompensated_polygons: region
                    .uncompensated_polygons
                    .as_deref()
                    .map(ir_to_wit_expolygons),
            },
        )
        .collect();
    let region_configs =
        project_slice_postprocess_region_configs(slices, region_map, declared_keys);
    host::SlicePostprocessViewData {
        regions,
        region_configs,
    }
}

/// Project committed SOURCE origins plus `RegionMapIR` configuration into the
/// deterministic WIT `RegionSegmentationView`.
///
/// Origins are enumerated from the authoritative committed `SliceIR` sources in
/// committed identity order — one row per full SOURCE origin, ordered by first
/// appearance and never sorted or deduplicated. `region_origins` carries each
/// origin's SOURCE region id together with that origin's own ordered
/// `variant_chain` (from `SlicedRegion.variant_chain`), in that order.
/// `region_support_configs` emits one
/// row per full SOURCE origin; the support-family aliases resolve through the
/// exact source-to-map address conversion (`region_map_key_for_sliced_region`),
/// so a sibling or base id can never satisfy the lookup.
pub fn project_region_segmentation_view(
    region_map_ir: &slicer_ir::RegionMapIR,
    slice_ir: &[slicer_ir::SliceIR],
) -> host::prepass::RegionSegmentationView {
    use host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::RegionSourceOrigin;

    // Group SOURCE origins by (layer, object) in committed first-appearance
    // order. Distinct origins that share a region id stay distinct rows.
    let mut grouped: Vec<((u32, String), Vec<&slicer_ir::SlicedRegion>)> = Vec::new();
    for slice in slice_ir {
        for region in &slice.regions {
            let index = grouped.iter().position(|((layer, object), _)| {
                *layer == slice.global_layer_index && *object == region.object_id
            });
            let origins = match index {
                Some(index) => &mut grouped[index].1,
                None => {
                    grouped.push((
                        (slice.global_layer_index, region.object_id.clone()),
                        Vec::new(),
                    ));
                    &mut grouped.last_mut().expect("group was just pushed").1
                }
            };
            origins.push(region);
        }
    }
    let entries: Vec<host::prepass::RegionSegmentationViewEntry> = grouped
        .into_iter()
        .map(
            |((layer_index, object_id), origins)| host::prepass::RegionSegmentationViewEntry {
                object_id,
                layer_index,
                // One row per full SOURCE origin: each origin carries the
                // committed `SlicedRegion.variant_chain` it was sliced with —
                // never a config-map address or an empty placeholder.
                region_origins: origins
                    .iter()
                    .map(|region| RegionSourceOrigin {
                        region_id: region.region_id.to_string(),
                        variant_chain: region
                            .variant_chain
                            .iter()
                            .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
                            .collect(),
                    })
                    .collect(),
            },
        )
        .collect();
    let mut region_support_configs = Vec::new();
    for slice in slice_ir {
        for region in &slice.regions {
            // Exact source-to-map address; never a map base or a sibling id.
            let address = crate::selection::region_map_key_for_sliced_region(
                slice.global_layer_index,
                region,
            );
            let (support_family, support_type) = match region_map_ir.entries.get(&address) {
                Some(plan) => {
                    let config = region_map_ir.config_for_raw(plan.config).to_config_map();
                    let string_value = |name: &str| match config.get(name) {
                        Some(slicer_ir::ConfigValue::String(value)) => Some(value.clone()),
                        _ => None,
                    };
                    (string_value("support_family"), string_value("support_type"))
                }
                None => (None, None),
            };
            region_support_configs.push(
                crate::host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::RegionSupportConfig {
                    object_id: region.object_id.clone(),
                    layer_index: slice.global_layer_index,
                    region_id: region.region_id.to_string(),
                    // Full SOURCE origin: the config row carries the chain of
                    // the committed `SlicedRegion` it describes, in exact
                    // committed order — never normalized or empty.
                    variant_chain: region
                        .variant_chain
                        .iter()
                        .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
                        .collect(),
                    support_family,
                    support_type,
                },
            );
        }
    }
    host::prepass::RegionSegmentationView {
        entries,
        region_support_configs,
    }
}

/// Project `SupportGeometryIR` into a deterministic WIT `SupportGeometryView`.
///
/// One row per full SOURCE origin: entries that differ only by ordered
/// `variant_chain` stay distinct and are never collapsed. Rows are sorted by
/// complete identity (layer, object, region, exact chain order) so HashMap
/// iteration order cannot leak into the view. The generated record carries
/// each origin's exact ordered chain, so two chain-differing origins project
/// as two rows with distinct visible chains, never one dropped row.
pub fn project_support_geometry_view(
    support_geometry_ir: &slicer_ir::SupportGeometryIR,
) -> host::prepass::SupportGeometryView {
    let mut ordered: Vec<_> = support_geometry_ir.entries.iter().collect();
    ordered.sort_by(|(left, _), (right, _)| {
        left.global_support_layer_index
            .cmp(&right.global_support_layer_index)
            .then_with(|| left.object_id.cmp(&right.object_id))
            .then_with(|| left.region_id.cmp(&right.region_id))
            .then_with(|| left.variant_chain.cmp(&right.variant_chain))
    });
    let sorted_entries: Vec<host::prepass::SupportGeometryViewEntry> = ordered
        .into_iter()
        .map(|(key, polygons)| host::prepass::SupportGeometryViewEntry {
            global_support_layer_index: key.global_support_layer_index,
            object_id: key.object_id.clone(),
            region_id: key.region_id.to_string(),
            // The chain distinguishes sibling origins even though the outlines
            // remain object-wide; taken verbatim from the IR key, no sorting.
            variant_chain: key
                .variant_chain
                .iter()
                .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
                .collect(),
            outlines: ir_to_wit_expolygons(polygons),
        })
        .collect();
    host::prepass::SupportGeometryView {
        entries: sorted_entries,
    }
}

/// Project host-owned support analysis into the planner's strategy-neutral view.
pub fn project_support_analysis_view(
    analysis: &slicer_ir::SupportAnalysisIR,
) -> host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportAnalysisView{
    use crate::host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types as types;

    let mut candidates: Vec<_> = analysis
        .candidates
        .iter()
        .map(|candidate| types::SupportAnalysisCandidate {
            id: candidate.id,
            geometry: ir_to_wit_expolygons(&candidate.geometry),
            object_id: candidate.source.object_id.clone(),
            region_id: candidate.source.region_id.to_string(),
            // Full SOURCE origin: the candidate's own `variant_chain` from
            // `SupportCandidateSource`, verbatim — never a pair-only identity.
            variant_chain: candidate
                .source
                .variant_chain
                .iter()
                .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
                .collect(),
            global_layer_index: candidate.source.global_layer_index,
            z_units: candidate.source.z_units,
            enforced: candidate.enforced,
            blocked: candidate.blocked,
        })
        .collect();
    candidates.sort_by(|left, right| {
        left.global_layer_index
            .cmp(&right.global_layer_index)
            .then_with(|| left.object_id.cmp(&right.object_id))
            .then_with(|| left.region_id.cmp(&right.region_id))
            .then_with(|| left.id.cmp(&right.id))
    });
    let project_geometry = |entries: &std::collections::HashMap<
        slicer_ir::SupportGeometryKey,
        Vec<slicer_ir::ExPolygon>,
    >| {
        // One row per full SOURCE origin; sort the IR keys by complete identity
        // (exact chain order included) so HashMap order cannot leak out.
        let mut ordered: Vec<_> = entries.iter().collect();
        ordered.sort_by(|(left, _), (right, _)| {
            left.global_support_layer_index
                .cmp(&right.global_support_layer_index)
                .then_with(|| left.object_id.cmp(&right.object_id))
                .then_with(|| left.region_id.cmp(&right.region_id))
                .then_with(|| left.variant_chain.cmp(&right.variant_chain))
        });
        ordered
            .into_iter()
            .map(|(key, polygons)| types::SupportAnalysisGeometryEntry {
                global_support_layer_index: key.global_support_layer_index,
                object_id: key.object_id.clone(),
                region_id: key.region_id.to_string(),
                // The chain distinguishes sibling origins even though the
                // polygons remain object-wide; taken verbatim from the IR
                // key, no sorting.
                variant_chain: key
                    .variant_chain
                    .iter()
                    .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
                    .collect(),
                polygons: ir_to_wit_expolygons(polygons),
            })
            .collect::<Vec<_>>()
    };
    let mut print_plane_occupancy: Vec<_> = analysis
        .print_plane_occupancy
        .iter()
        .map(|entry| types::SupportAnalysisPlaneEntry {
            global_support_layer_index: entry.global_support_layer_index,
            object_id: entry.object_id.clone(),
            polygons: ir_to_wit_expolygons(&entry.polygons),
        })
        .collect();
    print_plane_occupancy.sort_by(|left, right| {
        left.global_support_layer_index
            .cmp(&right.global_support_layer_index)
            .then_with(|| left.object_id.cmp(&right.object_id))
    });
    host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportAnalysisView {
        candidates,
        model_occupancy: project_geometry(&analysis.model_occupancy),
        print_plane_occupancy,
        termination_surfaces: project_geometry(&analysis.termination_surfaces),
        shared_settings: analysis
            .shared_settings
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        baseline_feasible_envelope: ir_to_wit_expolygons(&analysis.baseline_feasible_envelope),
        family_assignments: analysis
            .family_assignments
            .iter()
            .map(|(key, family_id)| types::SupportFamilyAssignment {
                object_id: key.object_id.clone(),
                region_id: key.region_id.to_string(),
                // Keyed by `SupportSourceKey`: chain-differing regions get
                // independent assignments, never a pair-only match; taken
                // verbatim from the key, no sorting.
                variant_chain: key
                    .variant_chain
                    .iter()
                    .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
                    .collect(),
                family_id: family_id.clone(),
            })
            .collect(),
        support_territory: project_geometry(&analysis.support_territory),
    }
}

// ── Slice / Perimeter region data builders ───────────────────────────────────

/// Convert a `SlicedRegion` from the IR into a `SliceRegionData` for the WIT resource.
///
/// `held_claims` is the resolved fill-role claim set for this module on this
/// region, computed by `validation::resolve_held_claims` against the region's
/// `ResolvedConfig.{top,bottom,bridge,sparse}_fill_holder`. The dispatcher
/// builds the `(ObjectId, RegionId) -> Vec<String>` map on
/// `HostExecutionContext.held_claims_per_region` before the WIT call;
/// `push_slice_regions` looks up each region and passes the slice in here.
///
/// `surface_classification` is used to resolve `region.nonplanar_surface` to a
/// `SurfaceGroup` record. Pass `None` when the IR is unavailable (e.g. in tests
/// that construct regions directly); the `surface_group` field will be `None`.
/// `global_layer_index` is the layer this region was sliced at; used to key
/// `SurfaceClassificationIR.overhang_quartile_polygons` (host-only aggregation
/// populated by `PrePass::OverhangAnnotation`, packet 106/107).
pub fn sliced_region_to_data(
    region: &slicer_ir::SlicedRegion,
    z: f32,
    held_claims: Vec<String>,
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
    global_layer_index: u32,
) -> SliceRegionData {
    sliced_region_to_data_with_prepared(
        region,
        z,
        held_claims,
        surface_classification,
        global_layer_index,
        None,
    )
}

/// Convert a region while consuming arena-prepared derived fields when present.
pub fn sliced_region_to_data_with_prepared(
    region: &slicer_ir::SlicedRegion,
    z: f32,
    held_claims: Vec<String>,
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
    global_layer_index: u32,
    prepared: Option<&slicer_ir::PreparedRegionData>,
) -> SliceRegionData {
    let view = slicer_sdk::views::SliceRegionView::from_ir(region, z, held_claims);
    let segment_annotations: Vec<SegmentAnnotationsEntry> = region
        .segment_annotations
        .iter()
        .map(|(semantic, poly_values)| SegmentAnnotationsEntry {
            semantic: ir_to_wit_paint_semantic(semantic),
            polygons: poly_values
                .iter()
                .map(|point_values| SegmentAnnotationsPolygon {
                    values: point_values
                        .iter()
                        .map(|opt| opt.as_ref().map(ir_to_wit_paint_value))
                        .collect(),
                })
                .collect(),
        })
        .collect();

    // Project the region's paint variant chain (carries the painted FuzzySkin
    // signal) so the guest's `variant-chain()` accessor can enable per-vertex
    // jitter without routing FuzzySkin through segment_annotations (D14).
    let variant_chain: Vec<(String, _)> = view
        .variant_chain()
        .iter()
        .map(|(name, value)| (name.clone(), ir_to_wit_paint_value(value)))
        .collect();

    // Resolve the surface group from SurfaceClassificationIR if available.
    let surface_group: Option<crate::host::layer::slicer::ir_handles::ir_handles::SurfaceGroup> =
        prepared
            .and_then(|p| p.surface_group.as_ref())
            .map(
                |g| crate::host::layer::slicer::ir_handles::ir_handles::SurfaceGroup {
                    id: g.id,
                    facet_indices: g.facet_indices.clone(),
                    z_min: g.z_min,
                    z_max: g.z_max,
                    area_mm2: g.area_mm2,
                    printable: g.printable,
                    shell_count: g.shell_count,
                },
            )
            .or_else(|| {
                region.nonplanar_surface.and_then(|sg_id| {
                    surface_classification
                        .and_then(|sc| sc.per_object.get(&region.object_id))
                        .and_then(|obj| obj.surface_groups.iter().find(|g| g.id == sg_id))
                        .map(
                            |g| crate::host::layer::slicer::ir_handles::ir_handles::SurfaceGroup {
                                id: g.id,
                                facet_indices: g.facet_indices.clone(),
                                z_min: g.z_min,
                                z_max: g.z_max,
                                area_mm2: g.area_mm2,
                                printable: g.printable,
                                shell_count: g.shell_count,
                            },
                        )
                })
            });

    // Clip this layer's overhang quartile bands to this region's own polygon
    // area. AC-1 requires bands to be exactly pre-filtered to the region's
    // polygon footprint, not merely AABB-adjacent to it. The AABB check below
    // is retained only as a cheap prefilter (fast-reject candidates whose
    // bounding boxes don't even overlap) — it is NOT the source of truth for
    // inclusion. Bands surviving the prefilter are exactly intersected against
    // `region.polygons` via `slicer_core::polygon_ops::intersection_ex`; any
    // band whose clipped result is empty is dropped entirely. `overhang_areas`
    // is then the union of the clipped bands, i.e. exactly the overhang
    // footprint that actually covers this region (AC-2).
    let region_bbox = expolygons_bbox(&region.polygons);
    let overhang_quartile_polygons: Vec<
        crate::host::layer::slicer::ir_handles::ir_handles::QuartileBand,
    > = prepared
        .map(|p| {
            p.overhang_quartile_polygons
                .iter()
                .map(
                    |band| crate::host::layer::slicer::ir_handles::ir_handles::QuartileBand {
                        quartile: band.quartile,
                        polygons: ir_to_wit_expolygons(&band.polygons),
                    },
                )
                .collect()
        })
        .unwrap_or_else(|| {
            surface_classification
                .and_then(|sc| {
                    sc.overhang_quartile_polygons
                        .get(&region.object_id)
                        .and_then(|by_layer| by_layer.get(&global_layer_index))
                })
                .map(|bands| {
                    bands
                        .iter()
                        .filter_map(|band| {
                            let prefiltered: Vec<slicer_ir::ExPolygon> = band
                                .polygons
                                .iter()
                                .filter(|poly| match region_bbox {
                                    Some(rb) => bbox_overlaps(rb, poly),
                                    None => false,
                                })
                                .cloned()
                                .collect();
                            if prefiltered.is_empty() {
                                return None;
                            }
                            let clipped: Vec<slicer_ir::ExPolygon> =
                                slicer_core::polygon_ops::intersection_ex(
                                    &prefiltered,
                                    &region.polygons,
                                );
                            if clipped.is_empty() {
                                None
                            } else {
                                Some(
                            crate::host::layer::slicer::ir_handles::ir_handles::QuartileBand {
                                quartile: band.quartile,
                                polygons: ir_to_wit_expolygons(&clipped),
                            },
                        )
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
    let overhang_areas: Vec<crate::host::layer::slicer::types::geometry::ExPolygon> = prepared
        .map(|p| ir_to_wit_expolygons(&p.overhang_areas))
        .unwrap_or_else(|| {
            let areas = surface_classification
                .and_then(|sc| {
                    sc.overhang_areas
                        .get(&region.object_id)
                        .and_then(|by_layer| by_layer.get(&global_layer_index))
                })
                .map(|areas| {
                    let prefiltered: Vec<slicer_ir::ExPolygon> = areas
                        .iter()
                        .filter(|poly| match region_bbox {
                            Some(rb) => bbox_overlaps(rb, poly),
                            None => false,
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
            ir_to_wit_expolygons(&areas)
        });
    let overhang_band_width_mm = prepared
        .map(|p| p.overhang_band_width_mm)
        .unwrap_or_else(|| {
            surface_classification
                .map(|sc| sc.overhang_band_width_mm)
                .unwrap_or(0.0)
        });
    let prev_layer_boundary: Vec<crate::host::layer::slicer::types::geometry::ExPolygon> = prepared
        .map(|p| ir_to_wit_expolygons(&p.prev_layer_boundary))
        .unwrap_or_else(|| {
            surface_classification
                .and_then(|sc| {
                    sc.prev_layer_boundaries
                        .get(&region.object_id)
                        .and_then(|by_layer| by_layer.get(&global_layer_index))
                })
                .map(|polygons| ir_to_wit_expolygons(polygons))
                .unwrap_or_default()
        });

    SliceRegionData {
        object_id: view.object_id().clone(),
        region_id: view.region_id().to_string(),
        polygons: ir_to_wit_expolygons(view.polygons()),
        infill_areas: ir_to_wit_expolygons(view.infill_areas()),
        effective_layer_height: view.effective_layer_height(),
        z: view.z(),
        variant_chain,
        has_nonplanar: view.has_nonplanar(),
        segment_annotations,
        needs_support: prepared.map_or_else(
            || view.derive_needs_support(surface_classification),
            |p| p.needs_support,
        ),
        top_shell_index: view.top_shell_index(),
        bottom_shell_index: view.bottom_shell_index(),
        top_solid_fill: ir_to_wit_expolygons(view.top_solid_fill()),
        bottom_solid_fill: ir_to_wit_expolygons(view.bottom_solid_fill()),
        top_surface_polygons: ir_to_wit_expolygons(view.top_surface_polygons()),
        bottom_surface_polygons: ir_to_wit_expolygons(view.bottom_surface_polygons()),
        internal_solid_fill: ir_to_wit_expolygons(view.internal_solid_fill()),
        is_bridge: view.is_bridge(),
        bridge_areas: ir_to_wit_expolygons(view.bridge_areas()),
        internal_bridge_areas: ir_to_wit_expolygons(view.internal_bridge_areas()),
        internal_bridge_angles_deg: view.internal_bridge_angles_deg().to_vec(),
        bridge_orientation_deg: view.bridge_orientation_deg(),
        sparse_infill_area: ir_to_wit_expolygons(view.sparse_infill_area()),
        sparse_infill_height_mm: view.sparse_infill_height_mm(),
        combined_sparse_infill_areas: ir_to_wit_expolygons(view.combined_sparse_infill_areas()),
        sparse_infill_void_areas: ir_to_wit_expolygons(view.sparse_infill_void_areas()),
        raft_fill: ir_to_wit_expolygons(view.raft_fill()),
        held_claims: view.held_claims().to_vec(),
        overhang_areas,
        overhang_quartile_polygons,
        overhang_band_width_mm,
        prev_layer_boundary,
        surface_group,
    }
}

/// Convert a `PerimeterRegion` from the IR into a `PerimeterRegionData` WIT resource.
pub fn perimeter_region_to_data(region: &slicer_ir::PerimeterRegion) -> PerimeterRegionData {
    let view = slicer_sdk::views::PerimeterRegionView::from_ir(region);
    PerimeterRegionData {
        object_id: view.object_id().clone(),
        region_id: view.region_id().to_string(),
        wall_loops: view.wall_loops().iter().map(ir_to_wit_wall_loop).collect(),
        infill_areas: ir_to_wit_expolygons(view.infill_areas()),
        // ADR-0028 fields default empty here; the Layer::InfillPostProcess
        // dispatch arm enriches them from SliceIR/RegionMapIR after
        // construction (crate::dispatch).
        sparse_infill_area: Vec::new(),
        top_solid_fill: Vec::new(),
        bottom_solid_fill: Vec::new(),
        internal_solid_fill: Vec::new(),
        bridge_areas: Vec::new(),
        raft_fill: Vec::new(),
        // Off-stage defaults: the four SliceIR-sourced accessors are populated
        // only by the Layer::InfillPostProcess enrichment (crate::dispatch /
        // crate::marshal::native), the same convention as the buckets above.
        z: 0.0,
        effective_layer_height: 0.0,
        top_shell_index: None,
        bottom_shell_index: None,
        tool_index: 0,
        wall_source_region_id: None,
        // Note: width and flow_factor are intentionally discarded here;
        // SeamPosition.point is used for diagnostics only.
        resolved_seam: view.resolved_seam().cloned().map(|sp| {
            (
                Point3 {
                    x: sp.point.x,
                    y: sp.point.y,
                    z: sp.point.z,
                },
                sp.wall_index,
            )
        }),
        variant_chain: view
            .variant_chain()
            .iter()
            .map(|(semantic, value)| (semantic.clone(), ir_to_wit_paint_value(value)))
            .collect(),
        // Note: width/flow_factor/overhang_quartile and `reason` are
        // intentionally discarded here, mirroring the resolved_seam
        // conversion above — the WIT `push-seam-candidate` write contract
        // never carried them (only `pos: point3, score: f32`), so there is
        // nothing to round-trip.
        seam_candidates: view
            .seam_candidates()
            .iter()
            .map(|sc| {
                (
                    Point3 {
                        x: sc.position.x,
                        y: sc.position.y,
                        z: sc.position.z,
                    },
                    sc.score,
                )
            })
            .collect(),
    }
}

// ── Harvest cores (WIT output → IR) ─────────────────────────────────────────
//
// These are the pure projection cores extracted from dispatch.rs's harvest_*
// wrapper functions (which keep the HostExecutionContext unwrapping).

/// Reject a raft band that is not a contiguous prefix of the push sequence.
///
/// Raft layers occupy global indices `0..N-1`; a raft-marked proposal pushed
/// after any model proposal is a contract violation, and the error names the
/// offending push position. Shared by both harvest legs (the WASM
/// `harvest_layer_plan_ir_from` and the native
/// `commit_native_prepass_response_with_inputs`) so their diagnostics are
/// byte-identical.
pub(crate) fn validate_raft_prefix_contiguity(is_raft_flags: &[bool]) -> Result<(), String> {
    let mut seen_model_layer = false;
    for (position, &is_raft) in is_raft_flags.iter().enumerate() {
        if is_raft {
            if seen_model_layer {
                return Err(format!(
                    "layer-plan-output: is-raft-prefix must be contiguous at the front of the push sequence; push position {position} is raft-marked but follows a non-raft layer"
                ));
            }
        } else {
            seen_model_layer = true;
        }
    }
    Ok(())
}

/// Pure core of `harvest_layer_plan_ir`: `LayerProposal`s → `LayerPlanIR`.
pub(crate) fn harvest_layer_plan_ir_from(
    proposals: Vec<host::prepass::LayerProposal>,
) -> Result<slicer_ir::LayerPlanIR, String> {
    use slicer_ir::{ActiveRegion, GlobalLayer, LayerPlanIR, ObjectLayerRef, ResolvedConfig};
    use std::collections::HashMap;

    const MAX_LAYERS: u32 = 100_000;

    let mut global_layers: Vec<GlobalLayer> = Vec::with_capacity(proposals.len());
    let mut object_participation: HashMap<String, Vec<ObjectLayerRef>> = HashMap::new();

    for (idx, proposal) in proposals.into_iter().enumerate() {
        let index = idx as u32;
        if index >= MAX_LAYERS {
            return Err(format!(
                "layer-plan-output: layer count exceeded maximum budget of {MAX_LAYERS}"
            ));
        }

        let mut active_regions: Vec<ActiveRegion> = Vec::new();

        for region_prop in proposal.active_regions {
            let region_id =
                host::parse_canonical_region_id(&region_prop.region_id).map_err(|reason| {
                    format!(
                        "layer-plan-output: region '{}'/'{}' has invalid region-id: {reason}",
                        region_prop.object_id, region_prop.region_id
                    )
                })?;
            if region_id == slicer_ir::MODIFIER_FOOTPRINT_REGION_ID
                || slicer_ir::is_modifier_namespace_id(region_id)
            {
                return Err(format!(
                    "layer-plan-output: region '{}'/'{}' uses a host-reserved modifier region-id",
                    region_prop.object_id, region_prop.region_id
                ));
            }
            active_regions.push(ActiveRegion {
                object_id: region_prop.object_id.clone(),
                region_id,
                resolved_config: ResolvedConfig::default(),
                effective_layer_height: region_prop.effective_layer_height,
                nonplanar_shell: None,
                is_catchup_layer: region_prop.is_catchup,
                catchup_z_bottom: region_prop.catchup_z_bottom,
                tool_index: 0,
            });

            let obj_refs = object_participation
                .entry(region_prop.object_id.clone())
                .or_default();
            let already_referenced = obj_refs.iter().any(|r| r.global_layer_index == index);

            if !already_referenced {
                obj_refs.push(ObjectLayerRef {
                    local_layer_index: obj_refs.len() as u32,
                    global_layer_index: index,
                    effective_layer_height: region_prop.effective_layer_height,
                });
            }
        }

        global_layers.push(GlobalLayer {
            index,
            z: proposal.z,
            active_regions,
            has_nonplanar: false,
            is_sync_layer: proposal.is_sync_layer,
            is_raft: proposal.is_raft_prefix,
        });
    }

    validate_raft_prefix_contiguity(&global_layers.iter().map(|l| l.is_raft).collect::<Vec<_>>())?;

    Ok(LayerPlanIR {
        global_layers,
        object_participation,
        ..Default::default()
    })
}

/// Restore host-only per-region configuration after a WASM layer-plan harvest.
pub(crate) fn restore_layer_plan_configs(
    plan: &mut slicer_ir::LayerPlanIR,
    input_layer_plan: Option<&slicer_ir::LayerPlanIR>,
    region_map: Option<&slicer_ir::RegionMapIR>,
    module_config: Option<&slicer_ir::ConfigView>,
) {
    for layer in &mut plan.global_layers {
        for region in &mut layer.active_regions {
            let resolved_config = region_map
                .and_then(|map| {
                    map.entries.iter().find_map(|(key, _)| {
                        (key.object_id == region.object_id && key.region_id == region.region_id)
                            .then(|| map.config_for(key).clone())
                    })
                })
                .or_else(|| {
                    input_layer_plan.and_then(|input| {
                        input.global_layers.iter().find_map(|input_layer| {
                            input_layer.active_regions.iter().find_map(|candidate| {
                                (candidate.object_id == region.object_id
                                    && candidate.region_id == region.region_id)
                                    .then(|| candidate.resolved_config.clone())
                            })
                        })
                    })
                })
                .or_else(|| {
                    input_layer_plan.and_then(|input| {
                        input.global_layers.iter().find_map(|input_layer| {
                            input_layer
                                .active_regions
                                .iter()
                                .find(|candidate| candidate.region_id == region.region_id)
                                .map(|candidate| candidate.resolved_config.clone())
                        })
                    })
                })
                .or_else(|| {
                    region_map.and_then(|map| {
                        map.entries.iter().find_map(|(key, _)| {
                            (key.region_id == region.region_id).then(|| map.config_for(key).clone())
                        })
                    })
                })
                .or_else(|| {
                    let mut config = slicer_ir::ResolvedConfig::default();
                    if let Some(value) = module_config.and_then(|view| view.get("support_type")) {
                        config
                            .extensions
                            .insert("support_type".to_string(), value.clone());
                    }
                    if let Some(value) = module_config.and_then(|view| view.get("support_family")) {
                        config
                            .extensions
                            .insert("support_family".to_string(), value.clone());
                    }
                    (!config.extensions.is_empty()).then_some(config)
                });
            if let Some(resolved_config) = resolved_config {
                region.resolved_config = resolved_config;
            }
        }
    }
}

#[allow(unreachable_patterns)]
fn convert_variant_chain(
    wit: &[(String, host::prepass::PaintValue)],
) -> Result<Vec<(String, slicer_ir::PaintValue)>, String> {
    wit.iter()
        .map(|(name, value)| {
            let value = match value {
                host::prepass::PaintValue::Flag(value) => slicer_ir::PaintValue::Flag(*value),
                host::prepass::PaintValue::Scalar(value) => slicer_ir::PaintValue::Scalar(*value),
                host::prepass::PaintValue::ToolIndex(value) => {
                    slicer_ir::PaintValue::ToolIndex(*value)
                }
                _ => {
                    return Err(format!(
                        "unsupported variant-chain paint value for '{name}'"
                    ))
                }
            };
            Ok((name.clone(), value))
        })
        .collect()
}

/// Pure core of `harvest_seam_plan_ir`: WIT `SeamPlanEntry`s → `SeamPlanIR`.
pub fn harvest_seam_plan_ir_from(
    seam_plan_entries: Vec<host::prepass::SeamPlanEntry>,
) -> Result<slicer_ir::SeamPlanIR, String> {
    use slicer_ir::SeamPosition;
    use slicer_ir::{RegionKey, ScoredSeamCandidate, SeamPlanEntry, SeamPlanIR};
    use std::collections::HashMap;

    let mut seen: HashMap<RegionKey, ()> = HashMap::new();
    let mut entries: Vec<SeamPlanEntry> = Vec::with_capacity(seam_plan_entries.len());

    for entry in seam_plan_entries.into_iter() {
        let region_id = host::parse_canonical_region_id(&entry.region_id).map_err(|reason| {
            format!(
                "seam-planning-output: region '{}'/'{}' has invalid identity: invalid region-id: {reason}",
                entry.object_id, entry.region_id
            )
        })?;

        let variant_chain = convert_variant_chain(&entry.variant_chain).map_err(|reason| {
            format!(
                "seam-planning-output: region '{}'/'{}' has invalid identity: {reason}",
                entry.object_id, entry.region_id
            )
        })?;

        let region_key = RegionKey {
            global_layer_index: entry.global_layer_index,
            object_id: entry.object_id.clone(),
            region_id,
            variant_chain,
        };

        let is_duplicate = seen.contains_key(&region_key);
        seen.insert(region_key.clone(), ());
        if is_duplicate {
            continue;
        }

        let scored_candidates: Vec<ScoredSeamCandidate> = entry
            .scored_candidates
            .iter()
            .map(|sc| ScoredSeamCandidate {
                position: slicer_ir::Point3WithWidth {
                    x: sc.position.x,
                    y: sc.position.y,
                    z: sc.position.z,
                    width: sc.position.width,
                    flow_factor: sc.position.flow_factor,
                    overhang_quartile: sc.position.overhang_quartile,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                },
                score: sc.score,
                reason: match sc.reason.tag.as_str() {
                    "concave" => slicer_ir::SeamReason::Concave,
                    "sharp" => slicer_ir::SeamReason::Sharp,
                    "user_forced" => slicer_ir::SeamReason::UserForced,
                    _ => slicer_ir::SeamReason::Aligned,
                },
            })
            .collect();

        let chosen_candidate = SeamPosition {
            point: slicer_ir::Point3WithWidth {
                x: entry.chosen_position.x,
                y: entry.chosen_position.y,
                z: entry.chosen_position.z,
                width: entry.chosen_position.width,
                flow_factor: entry.chosen_position.flow_factor,
                overhang_quartile: entry.chosen_position.overhang_quartile,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            },
            wall_index: entry.chosen_wall_index,
        };

        entries.push(SeamPlanEntry {
            region_key,
            chosen_candidate,
            scored_candidates,
        });
    }

    Ok(SeamPlanIR {
        entries,
        ..Default::default()
    })
}

/// Pure core of `harvest_support_plan_ir`: WIT `SupportPlanEntry`s → `SupportPlanIR`.
pub(crate) fn harvest_support_plan_ir_from(
    support_plan_entries: Vec<host::prepass::SupportPlanEntry>,
    raft_plan: Option<host::prepass::RaftPlan>,
) -> Result<slicer_ir::SupportPlanIR, String> {
    use slicer_ir::{
        RaftPlan, SupportPlanDeclineReason, SupportPlanEntry, SupportPlanIR, SupportPlanRole,
        SupportPlanRoleRegion, SupportPlanSkeleton,
    };

    let mut entries: Vec<SupportPlanEntry> = Vec::with_capacity(support_plan_entries.len());

    for entry in support_plan_entries.into_iter() {
        let region_id = host::parse_canonical_region_id(&entry.region_id).map_err(|reason| {
            format!(
                "support-generation-output: region '{}'/'{}' has invalid region-id: {reason}",
                entry.object_id, entry.region_id
            )
        })?;

        // Convert first so the paired-vector rule is checked by its one owner
        // (`slicer_ir::SupportPlanSkeleton::validate`) on the IR value.
        let skeleton = entry.skeleton.map(|s| SupportPlanSkeleton {
            points: s
                .points
                .into_iter()
                .map(|p| slicer_ir::Point3 {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                })
                .collect(),
            wall_counts: s.wall_counts,
        });
        if let Some(skeleton) = skeleton.as_ref() {
            let validation = skeleton.validate();
            validation.map_err(|e| format!("support-generation-output: skeleton {e}"))?;
        }

        entries.push(SupportPlanEntry {
            global_layer_index: entry.global_layer_index,
            object_id: entry.object_id,
            region_id,
            family_id: entry.family_id,
            demand_ids: entry.demand_ids,
            body_ids: entry.body_ids,
            anchor_layer_index: entry.anchor_layer_index,
            anchor_z: entry.anchor_z,
            roles: entry
                .roles
                .into_iter()
                .map(|r| SupportPlanRoleRegion {
                    role: match r.role {
                        host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanRole::SupportBody => SupportPlanRole::SupportBody,
                        host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanRole::TopInterface => {
                            SupportPlanRole::TopInterface
                        }
                        host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanRole::BaseInterface => {
                            SupportPlanRole::BaseInterface
                        }
                        host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanRole::BottomInterface => {
                            SupportPlanRole::BottomInterface
                        }
                        host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanRole::RaftRelated => SupportPlanRole::RaftRelated,
                    },
                    regions: crate::marshal::wit_to_ir_expolygons(&r.regions),
                })
                .collect(),
            skeleton,
            capabilities: entry.capabilities,
            provenance: entry.provenance,
            decline_reason: entry.decline_reason.map(|r| match r {
                host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanDeclineReason::DeclinedPolicy => {
                    SupportPlanDeclineReason::DeclinedPolicy
                }
                host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanDeclineReason::NoRoute => {
                    SupportPlanDeclineReason::NoRoute
                }
                host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanDeclineReason::Blocked => {
                    SupportPlanDeclineReason::Blocked
                }
                host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::SupportPlanDeclineReason::UnsupportedMode => {
                    SupportPlanDeclineReason::UnsupportedMode
                }
            }),
            // Full plan source chain: the WIT `support-plan-entry` now carries
            // the authored origin chain; convert it verbatim (no sorting,
            // never a sibling's chain or an empty placeholder). Mirrors the
            // native leg's `entry.variant_chain.clone()` harvest.
            variant_chain: convert_variant_chain(&entry.variant_chain)?,
        });
    }

    Ok(SupportPlanIR {
        entries,
        raft_plan: raft_plan.map(|plan| RaftPlan {
            raft_layers: plan.raft_layers,
            raft_first_layer_density: plan.raft_first_layer_density,
            base_raft_layers: plan.base_raft_layers,
            interface_raft_layers: plan.interface_raft_layers,
        }),
        ..Default::default()
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{harvest_layer_plan_ir_from, harvest_support_plan_ir_from};
    use crate::host::prepass_layer_planning::LayerProposal;
    use crate::host::prepass_layer_planning::slicer::prepass_layer_planning::layer_planning_types::RegionLayerProposal;
    use crate::host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::{
        SupportPlanEntry, SupportPlanRole, SupportPlanRoleRegion,
    };

    /// The seam-planning projection must carry each region's FULL identity —
    /// including the paint `variant_chain` — into
    /// `SeamPlanningRegionInput`. A chain dropped here would make the planner
    /// emit one entry per base region and every painted variant would then
    /// either borrow it or degrade; painting could never change the seam.
    #[test]
    fn seam_planning_projection_carries_the_variant_chain() {
        use slicer_ir::{
            PaintValue, Point2, Polygon, SliceIR, SlicedRegion, CURRENT_SLICE_IR_SCHEMA_VERSION,
        };

        let square = |x: f32| Polygon {
            points: vec![
                Point2::from_mm(x, 0.0),
                Point2::from_mm(x + 10.0, 0.0),
                Point2::from_mm(x + 10.0, 10.0),
                Point2::from_mm(x, 10.0),
            ],
        };
        let region = |region_id: u64, chain: Vec<(String, PaintValue)>| SlicedRegion {
            object_id: "object-a".to_string(),
            region_id,
            variant_chain: chain,
            polygons: vec![slicer_ir::ExPolygon {
                contour: square(0.0),
                holes: Vec::new(),
            }],
            ..Default::default()
        };
        let slice = SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 2,
            z: 0.4,
            regions: vec![
                region(7, Vec::new()),
                region(7, vec![("material".to_string(), PaintValue::ToolIndex(1))]),
            ],
        };

        let view = super::project_seam_planning_view(
            &[slice],
            None,
            None,
            &slicer_ir::ConfigView::from_map(std::collections::HashMap::new()),
        );

        assert_eq!(
            view.regions.len(),
            2,
            "both variants must project as independent planning inputs: {:#?}",
            view.regions
        );
        let mut chains: Vec<_> = view
            .regions
            .iter()
            .map(|region| region.variant_chain.clone())
            .collect();
        chains.sort_by_key(std::vec::Vec::len);
        assert_eq!(chains.len(), 2, "one planning input per variant");
        assert!(
            chains[0].is_empty(),
            "the base variant keeps an empty chain"
        );
        assert_eq!(chains[1].len(), 1, "one chain entry on the painted variant");
        assert_eq!(chains[1][0].0, "material");
        assert!(
            matches!(chains[1][0].1, crate::host::PaintValue::ToolIndex(1)),
            "the painted variant's chain must survive projection, got {:?}",
            chains[1][0].1
        );
    }

    #[test]
    fn base_interface_role_round_trips_both_legs() {
        // exhaustive: WIT SupportPlanEntry has no Default; the fixture pins every field explicitly
        let wit_entry = SupportPlanEntry {
            global_layer_index: 3,
            object_id: "object-a".into(),
            region_id: "7".into(),
            variant_chain: Vec::new(), // empty is exact, never a wildcard
            family_id: "tree".into(),
            demand_ids: vec![],
            body_ids: vec![],
            anchor_layer_index: 3,
            anchor_z: 42_000,
            roles: vec![SupportPlanRoleRegion {
                role: SupportPlanRole::BaseInterface,
                regions: vec![],
            }],
            skeleton: None,
            capabilities: vec![],
            provenance: vec![],
            decline_reason: None,
        };

        let ir = harvest_support_plan_ir_from(vec![wit_entry], None).expect("WIT to IR");
        assert_eq!(
            ir.entries[0].roles[0].role,
            slicer_ir::SupportPlanRole::BaseInterface
        );

        let native_roles = crate::marshal::native::native_support_plan_roles(&ir.entries[0].roles);
        assert_eq!(
            native_roles[0].role,
            slicer_ir::SupportPlanRole::BaseInterface
        );
    }

    #[test]
    fn layer_plan_rejects_host_reserved_modifier_region_ids() {
        let proposal = LayerProposal {
            z: 0.2,
            // exhaustive: WIT RegionLayerProposal has no Default; the fixture pins every field explicitly
            active_regions: vec![RegionLayerProposal {
                object_id: "object-a".into(),
                region_id: (1_u64 << 63).to_string(),
                effective_layer_height: 0.2,
                is_catchup: false,
                catchup_z_bottom: 0.0,
            }],
            is_raft_prefix: false,
            is_sync_layer: false,
        };

        let error = harvest_layer_plan_ir_from(vec![proposal])
            .expect_err("modifier namespace ids must not be module-authored base regions");
        assert!(error.contains("host-reserved modifier region-id"));
    }

    #[test]
    fn layer_plan_accepts_ordinary_ids_that_need_no_modifier_children() {
        let proposal = LayerProposal {
            z: 0.2,
            // exhaustive: WIT RegionLayerProposal has no Default; the fixture pins every field explicitly
            active_regions: vec![RegionLayerProposal {
                object_id: "object-a".into(),
                region_id: ((1_u64 << 63) - 1).to_string(),
                effective_layer_height: 0.2,
                is_catchup: false,
                catchup_z_bottom: 0.0,
            }],
            is_raft_prefix: false,
            is_sync_layer: false,
        };

        harvest_layer_plan_ir_from(vec![proposal])
            .expect("an ordinary module-authored id is valid without modifier children");
    }

    /// A push sequence expressed once, replayed onto both harvest legs.
    /// Each tuple is `(z, is_raft)` in push order.
    const RAFT_PUSH_SEQUENCE: &[(f32, bool)] =
        &[(0.30, true), (0.60, true), (0.80, false), (1.00, false)];

    fn wit_proposals(seq: &[(f32, bool)]) -> Vec<LayerProposal> {
        seq.iter()
            .map(|&(z, is_raft)| LayerProposal {
                z,
                // exhaustive: WIT RegionLayerProposal has no Default; the fixture pins every field explicitly
                active_regions: vec![RegionLayerProposal {
                    object_id: "object-a".into(),
                    region_id: "1".into(),
                    effective_layer_height: 0.2,
                    is_catchup: false,
                    catchup_z_bottom: 0.0,
                }],
                is_raft_prefix: is_raft,
                is_sync_layer: false,
            })
            .collect()
    }

    fn native_response(seq: &[(f32, bool)]) -> slicer_sdk::native::NativePrepassResponse {
        let mut output = slicer_sdk::prepass_builders::LayerPlanOutput::new();
        for &(z, is_raft) in seq {
            output
                .push_layer(slicer_sdk::prepass_types::LayerProposal {
                    z,
                    active_regions: vec![slicer_sdk::prepass_types::RegionLayerProposal {
                        object_id: "object-a".into(),
                        region_id: "1".into(),
                        effective_layer_height: 0.2,
                        ..Default::default()
                    }],
                    is_raft,
                    is_sync_layer: false,
                })
                .expect("push_layer");
        }
        // exhaustive: layer-planning-only native response; every other stage slot is None
        slicer_sdk::native::NativePrepassResponse {
            mesh_analysis: None,
            layer_plan: Some(output),
            paint_segmentation: None,
            seam_planning: None,
            slice_postprocess: None,
            support_geometry: None,
        }
    }

    fn native_markers(seq: &[(f32, bool)]) -> Result<Vec<(u32, bool)>, String> {
        let response = native_response(seq);
        let out = crate::marshal::native::commit_native_prepass_response_with_inputs(
            &response,
            "PrePass::LayerPlanning",
            None,
            None,
            None,
        )?;
        match out {
            slicer_core::PrepassStageOutput::LayerPlan(plan) => Ok(plan
                .global_layers
                .iter()
                .map(|l| (l.index, l.is_raft))
                .collect()),
            _ => Err("native leg returned a non-layer-plan stage output".to_string()),
        }
    }

    fn wit_markers(seq: &[(f32, bool)]) -> Result<Vec<(u32, bool)>, String> {
        let plan = harvest_layer_plan_ir_from(wit_proposals(seq))?;
        Ok(plan
            .global_layers
            .iter()
            .map(|l| (l.index, l.is_raft))
            .collect())
    }

    /// AC-2: both harvest legs copy `is-raft-prefix` onto `GlobalLayer.is_raft`
    /// and leave index assignment at `0..` in push order, so the same push
    /// sequence yields identical `(index, is_raft)` pairs on either leg.
    #[test]
    fn raft_marker_identical_on_both_legs() {
        let expected: Vec<(u32, bool)> = RAFT_PUSH_SEQUENCE
            .iter()
            .enumerate()
            .map(|(i, &(_, is_raft))| (i as u32, is_raft))
            .collect();

        let wit = wit_markers(RAFT_PUSH_SEQUENCE).expect("WIT leg harvests a raft-prefixed plan");
        let native =
            native_markers(RAFT_PUSH_SEQUENCE).expect("native leg commits a raft-prefixed plan");

        assert_eq!(wit, expected, "WIT leg (index, is_raft) pairs");
        assert_eq!(native, expected, "native leg (index, is_raft) pairs");
        assert_eq!(wit, native, "both legs must agree on (index, is_raft)");
    }

    /// AC-N1: a raft-marked proposal pushed AFTER a model proposal is rejected
    /// on both legs, with an error naming the offending push position.
    #[test]
    fn noncontiguous_raft_band_rejected() {
        // Push position 2 is raft-marked but follows a non-raft layer.
        let bad: &[(f32, bool)] = &[(0.30, true), (0.60, false), (0.80, true)];

        let wit_err = wit_markers(bad).expect_err("WIT leg must reject a non-contiguous raft band");
        let native_err =
            native_markers(bad).expect_err("native leg must reject a non-contiguous raft band");

        for (leg, err) in [("wit", &wit_err), ("native", &native_err)] {
            assert!(
                err.contains("push position 2"),
                "{leg} leg error must name the offending push position, got: {err}"
            );
            assert!(
                err.contains("is-raft-prefix"),
                "{leg} leg error must name the offending field, got: {err}"
            );
        }
        assert_eq!(wit_err, native_err, "both legs must report the same error");
    }
}

/// Pure core of `harvest_mesh_analysis_auxiliary`.
pub(crate) fn harvest_mesh_analysis_auxiliary_from(
    mesh_analysis_annotations: Vec<(String, host::prepass::FacetAnnotation)>,
    mesh_analysis_surface_groups: Vec<(String, host::prepass::SurfaceGroupProposal)>,
) -> slicer_core::MeshAnalysisAuxiliary {
    use host::prepass as pm;
    use slicer_core::{
        FacetAnnotationRecord, FacetClassRecord, MeshAnalysisAuxiliary, SurfaceGroupRecord,
    };

    let facet_annotations = mesh_analysis_annotations
        .into_iter()
        .map(|(obj, ann)| {
            let classification = match ann.classification {
                pm::FacetClass::Normal => FacetClassRecord::Normal,
                pm::FacetClass::NearHorizontal => FacetClassRecord::NearHorizontal,
                pm::FacetClass::Overhang => FacetClassRecord::Overhang,
                pm::FacetClass::Bridge => FacetClassRecord::Bridge,
                pm::FacetClass::TopSurface => FacetClassRecord::TopSurface,
                pm::FacetClass::BottomSurface => FacetClassRecord::BottomSurface,
            };
            (
                obj,
                FacetAnnotationRecord {
                    facet_index: ann.facet_index,
                    slope_angle_deg: ann.slope_angle_deg,
                    classification,
                },
            )
        })
        .collect();

    let surface_groups = mesh_analysis_surface_groups
        .into_iter()
        .map(|(obj, grp)| {
            (
                obj,
                SurfaceGroupRecord {
                    facet_indices: grp.facet_indices,
                    z_min: grp.z_min,
                    z_max: grp.z_max,
                    shell_count: grp.shell_count,
                },
            )
        })
        .collect();

    MeshAnalysisAuxiliary {
        facet_annotations,
        surface_groups,
    }
}
