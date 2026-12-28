//! Native SDK transport for the marshalling boundary.
//!
//! This module deliberately feeds the same collected-output accumulators used
//! by the WASM transport.  Consequently validation, origin bucketing, and IR
//! conversion remain single-sourced in `out.rs`.

use std::collections::HashMap;

use slicer_ir::SupportPlanIR;
use slicer_sdk::builders::{InfillOutputBuilder, PerimeterOutputBuilder, SupportOutputBuilder};
use slicer_sdk::native::{
    NativeFinalizationRequest, NativeFinalizationResponse, NativeLayerRequest, NativeLayerResponse,
    NativePostpassInput, NativePostpassRequest, NativePostpassResponse, NativePrepassRequest,
    NativePrepassResponse,
};
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::prepass_types::{
    LayerPlanView, MeshObjectView, RegionSegmentationView, SupportAnalysisView, SupportGeometryView,
};
use slicer_sdk::traits::LayerCollectionView;
use slicer_sdk::traits::PaintRegionLayerView;
use slicer_sdk::views::{PerimeterRegionView, SliceRegionView};

use super::out::AuthoredColoringContext;
use super::{bbox_overlaps, expolygons_bbox};
use crate::binding::{
    CompiledModuleLive, FinalizationStageInput, LayerStageInput, PostpassStageInput,
    PrepassStageInput,
};
use crate::marshal::{
    canonical_effective_layer_height, convert_infill_output, convert_perimeter_output,
    convert_support_output_with_plan, ir_to_wit_expolygons, ir_to_wit_extrusion_path,
    ir_to_wit_extrusion_role, ir_to_wit_wall_loop, GcodeCommandCollected, InfillOutputCollected,
    OriginId, PerimeterOutputCollected, SupportOutputCollected,
};
use crate::selection::{LayerSelection, LayerTargetSource};

pub(crate) fn native_support_plan_roles(
    roles: &[slicer_ir::SupportPlanRoleRegion],
) -> Vec<slicer_ir::SupportPlanRoleRegion> {
    roles
        .iter()
        .map(|role| slicer_ir::SupportPlanRoleRegion {
            role: match role.role {
                slicer_ir::SupportPlanRole::SupportBody => slicer_ir::SupportPlanRole::SupportBody,
                slicer_ir::SupportPlanRole::TopInterface => {
                    slicer_ir::SupportPlanRole::TopInterface
                }
                slicer_ir::SupportPlanRole::BaseInterface => {
                    slicer_ir::SupportPlanRole::BaseInterface
                }
                slicer_ir::SupportPlanRole::BottomInterface => {
                    slicer_ir::SupportPlanRole::BottomInterface
                }
                slicer_ir::SupportPlanRole::RaftRelated => slicer_ir::SupportPlanRole::RaftRelated,
            },
            regions: role.regions.clone(),
        })
        .collect()
}

fn origin(value: &Option<slicer_sdk::builders::RegionOrigin>) -> Option<OriginId> {
    value.as_ref().map(|origin| OriginId {
        object_id: origin.object_id.clone(),
        region_id: origin.region_id,
        variant_chain: origin.variant_chain.clone(),
    })
}

/// The origin the wasm leg assigns to an untagged push made before any
/// explicit origin, derived from the native request.
///
/// On the wasm leg the macro glue materializes every region view up front
/// (`__slicer_adapt_slice_regions` / `__slicer_adapt_perimeter_regions` in
/// `slicer-macros`), and every accessor it calls `touch_*`es the host's
/// `current_slice_region` / `current_perimeter_region`. Each layer world
/// adapts exactly one view list, so once the guest body runs, the host's
/// fallback is the LAST region of that list (`effective_perimeter_origin`
/// and the support builders' `explicit → current_slice_region` chain in
/// `crates/slicer-wasm-host/src/host.rs`). The native leg has no transport
/// to touch, so it reproduces that result from the request instead.
///
/// Stages whose world adapts `PerimeterRegionView`s resolve against
/// `perimeter_regions`; every other layer stage adapts `SliceRegionView`s.
pub fn native_untagged_origin_fallback(request: &NativeLayerRequest) -> Option<OriginId> {
    match request.stage_export {
        "Layer::PerimetersPostProcess" | "Layer::InfillPostProcess" | "Layer::PathOptimization" => {
            request
                .perimeter_regions
                .as_ref()
                .and_then(|regions| regions.last())
                .map(|view| OriginId {
                    object_id: view.object_id().clone(),
                    region_id: *view.region_id(),
                    variant_chain: view.variant_chain().to_vec(),
                })
        }
        _ => request.regions.last().map(|view| OriginId {
            object_id: view.object_id().clone(),
            region_id: *view.region_id(),
            variant_chain: view.variant_chain().to_vec(),
        }),
    }
}

/// Resolves untagged pushes exactly as the wasm leg's drain does.
///
/// The macro drain (`__slicer_drain_infill` / `_perimeter` / `_support`)
/// replays pushes category by category and calls `set-current-origin` before
/// every tagged one; the host keeps that explicit origin until the next call,
/// so an untagged push inherits the most recent explicit origin in DRAIN order
/// and falls back to the touched view (`fallback`) only before the first one.
struct DrainOrigin {
    explicit: Option<OriginId>,
    fallback: Option<OriginId>,
}

impl DrainOrigin {
    fn new(fallback: Option<OriginId>) -> Self {
        Self {
            explicit: None,
            fallback,
        }
    }

    fn resolve(&mut self, tag: &mut Option<OriginId>) {
        match tag {
            Some(origin) => self.explicit = Some(origin.clone()),
            None => *tag = self.explicit.clone().or_else(|| self.fallback.clone()),
        }
    }

    fn resolve_all(&mut self, tags: &mut [Option<OriginId>]) {
        for tag in tags {
            self.resolve(tag);
        }
    }
}

fn resolve_infill_origins(collected: &mut InfillOutputCollected, fallback: Option<OriginId>) {
    let mut drain = DrainOrigin::new(fallback);
    drain.resolve_all(&mut collected.sparse_path_origins);
    drain.resolve_all(&mut collected.solid_path_origins);
    drain.resolve_all(&mut collected.ironing_path_origins);
    drain.resolve_all(&mut collected.raft_fill_origins);
}

fn resolve_perimeter_origins(collected: &mut PerimeterOutputCollected, fallback: Option<OriginId>) {
    let mut drain = DrainOrigin::new(fallback);
    drain.resolve_all(&mut collected.wall_loop_origins);
    // The drain skips an empty `set_infill_areas` call entirely (no
    // `set-current-origin`, no push), so it neither sets nor reads the origin.
    for (areas, tag) in collected
        .infill_areas
        .iter()
        .zip(collected.infill_areas_origins.iter_mut())
    {
        if !areas.is_empty() {
            drain.resolve(tag);
        }
    }
    drain.resolve_all(&mut collected.seam_candidate_origins);
    drain.resolve_all(&mut collected.rotated_wall_loop_origins);
    if collected.resolved_seam.is_some() {
        drain.resolve(&mut collected.resolved_seam_origin);
    }
}

fn resolve_support_origins(collected: &mut SupportOutputCollected, fallback: Option<OriginId>) {
    let mut drain = DrainOrigin::new(fallback);
    drain.resolve_all(&mut collected.support_path_origins);
    drain.resolve_all(&mut collected.interface_path_origins);
    drain.resolve_all(&mut collected.raft_path_origins);
}

fn native_paint_layers(
    paint_data: &slicer_ir::FacetPaintData,
) -> Vec<slicer_sdk::prepass_types::PaintLayerView> {
    paint_data
        .layers
        .iter()
        .map(crate::marshal::ir_to_wit_paint_layer_view)
        .map(|layer| slicer_sdk::prepass_types::PaintLayerView {
            semantic: layer.semantic,
            facet_values: layer
                .facet_values
                .into_iter()
                .map(|value| value.map(native_paint_value))
                .collect(),
            strokes: layer
                .strokes
                .into_iter()
                .map(|stroke| slicer_sdk::prepass_types::PaintStrokeView {
                    triangles: stroke
                        .triangles
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|points| {
                            [
                                [points[0].x, points[0].y, points[0].z],
                                [points[1].x, points[1].y, points[1].z],
                                [points[2].x, points[2].y, points[2].z],
                            ]
                        })
                        .collect(),
                    semantic: stroke.semantic,
                    value: native_paint_value(stroke.value),
                })
                .collect(),
        })
        .collect()
}

fn native_paint_value(
    value: crate::host::prepass::PaintValueView,
) -> slicer_sdk::prepass_types::PaintValueView {
    match value {
        crate::host::prepass::PaintValueView::Flag(value) => {
            slicer_sdk::prepass_types::PaintValueView {
                kind: "flag".to_string(),
                flag: Some(value),
                scalar: None,
                tool_index: None,
            }
        }
        crate::host::prepass::PaintValueView::Scalar(value) => {
            slicer_sdk::prepass_types::PaintValueView {
                kind: "scalar".to_string(),
                flag: None,
                scalar: Some(value),
                tool_index: None,
            }
        }
        crate::host::prepass::PaintValueView::ToolIndex(value) => {
            slicer_sdk::prepass_types::PaintValueView {
                kind: "tool_index".to_string(),
                flag: None,
                scalar: None,
                tool_index: Some(value),
            }
        }
    }
}

/// Populate the four `SurfaceClassificationIR`-derived fields on a native
/// `SliceRegionView`, mirroring the wasm leg's `sliced_region_to_data`
/// (`crates/slicer-wasm-host/src/marshal/in_.rs`) exactly — same surface-group
/// resolution by id, same AABB prefilter + exact `intersection_ex` clip with
/// empty-band drop, same flatten for `overhang_areas`, same
/// `prev_layer_boundaries` lookup. Without this the native/integrated leg hands
/// every module empty anchors while the wasm leg sees real data.
///
/// `global_layer_index` must be `SliceIR::global_layer_index` (the key used by
/// `SurfaceClassificationIR.overhang_quartile_polygons` /
/// `prev_layer_boundaries`), not the per-object layer index.
fn populate_surface_classification_fields(
    view: &mut SliceRegionView,
    region: &slicer_ir::SlicedRegion,
    surface_classification: Option<&slicer_ir::SurfaceClassificationIR>,
    global_layer_index: u32,
) {
    let surface_group = region.nonplanar_surface.and_then(|sg_id| {
        surface_classification
            .and_then(|sc| sc.per_object.get(&region.object_id))
            .and_then(|obj| obj.surface_groups.iter().find(|g| g.id == sg_id))
            .cloned()
    });
    view.set_surface_group(surface_group);

    let region_bbox = expolygons_bbox(&region.polygons);
    let overhang_quartile_polygons: Vec<slicer_ir::slice_ir::QuartileBand> = surface_classification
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
                        slicer_core::polygon_ops::intersection_ex(&prefiltered, &region.polygons);
                    if clipped.is_empty() {
                        None
                    } else {
                        Some(slicer_ir::slice_ir::QuartileBand {
                            quartile: band.quartile,
                            polygons: clipped,
                        })
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let overhang_areas: Vec<slicer_ir::ExPolygon> = surface_classification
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
    view.set_overhang_quartile_polygons(overhang_quartile_polygons);
    view.set_overhang_areas(overhang_areas);
    view.set_overhang_band_width_mm(
        surface_classification
            .map(|sc| sc.overhang_band_width_mm)
            .unwrap_or(0.0),
    );

    let prev_layer_boundary: Vec<slicer_ir::ExPolygon> = surface_classification
        .and_then(|sc| {
            sc.prev_layer_boundaries
                .get(&region.object_id)
                .and_then(|by_layer| by_layer.get(&global_layer_index))
        })
        .cloned()
        .unwrap_or_default();
    view.set_prev_layer_boundary(prev_layer_boundary);
}

/// Build a standalone native layer projection without a `GlobalLayer` eligibility
/// gate. Live dispatch uses [`build_native_layer_request_for_layer`] instead.
pub fn build_native_layer_request(
    stage_export: &'static str,
    layer_index: u32,
    input: &LayerStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    held_claims_map: &HashMap<(String, String), Vec<String>>,
) -> NativeLayerRequest {
    build_native_layer_request_with_raft(
        stage_export,
        layer_index,
        input,
        module,
        held_claims_map,
        false,
    )
}

/// Variant of [`build_native_layer_request`] that also carries the current
/// layer's `GlobalLayer.is_raft` onto the paint view, mirroring the wasm leg's
/// `paint-region-layer-view.is-raft` accessor. Live native dispatch calls
/// [`build_native_layer_request_for_layer`]; without raft
/// propagation the native `PaintRegionLayerView::is_raft` would silently return
/// `false` on every layer.
pub fn build_native_layer_request_with_raft(
    stage_export: &'static str,
    layer_index: u32,
    input: &LayerStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    held_claims_map: &HashMap<(String, String), Vec<String>>,
    is_raft: bool,
) -> NativeLayerRequest {
    build_native_layer_request_impl(
        stage_export,
        layer_index,
        input,
        module,
        held_claims_map,
        is_raft,
        None,
    )
}

/// Build the live native request with the same active-region gate and
/// per-region config resolution used by WASM dispatch.
pub fn build_native_layer_request_for_layer(
    stage_export: &'static str,
    layer: &slicer_ir::GlobalLayer,
    input: &LayerStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    held_claims_map: &HashMap<(String, String), Vec<String>>,
) -> NativeLayerRequest {
    build_native_layer_request_impl(
        stage_export,
        layer.index,
        input,
        module,
        held_claims_map,
        layer.is_raft,
        Some(layer),
    )
}

fn native_region_config(
    map: &slicer_ir::RegionMapIR,
    key: &slicer_ir::RegionKey,
    declared_keys: &[String],
) -> slicer_ir::ConfigView {
    slicer_scheduler::execution_plan::project_declared_config_view(
        map.config_for(key),
        declared_keys.iter().map(String::as_str),
    )
}

fn native_region_origin(
    object_id: &str,
    region_id: u64,
    variant_chain: &[(String, slicer_ir::PaintValue)],
) -> OriginId {
    OriginId {
        object_id: object_id.to_owned(),
        region_id: crate::selection::map_space_region_id(region_id, variant_chain),
        variant_chain: variant_chain.to_vec(),
    }
}

fn normalize_host_paint_value(value: &slicer_ir::PaintValue) -> slicer_ir::PaintValue {
    slicer_ir::paint_wire::degrade_paint_value(value)
}

fn normalize_host_variant_chain(
    chain: &[(String, slicer_ir::PaintValue)],
) -> Vec<(String, slicer_ir::PaintValue)> {
    chain
        .iter()
        .map(|(name, value)| (name.clone(), normalize_host_paint_value(value)))
        .collect()
}

fn normalize_host_segment_annotations(
    annotations: &std::collections::HashMap<
        slicer_ir::PaintSemantic,
        Vec<Vec<Option<slicer_ir::PaintValue>>>,
    >,
) -> std::collections::HashMap<slicer_ir::PaintSemantic, Vec<Vec<Option<slicer_ir::PaintValue>>>> {
    annotations
        .iter()
        .map(|(semantic, polygons)| {
            (
                semantic.clone(),
                polygons
                    .iter()
                    .map(|poly| {
                        poly.iter()
                            .map(|opt| opt.as_ref().map(normalize_host_paint_value))
                            .collect()
                    })
                    .collect(),
            )
        })
        .collect()
}

fn native_slice_region_view(
    region: &slicer_ir::SlicedRegion,
    z: f32,
    held_claims: Vec<String>,
    config: slicer_ir::ConfigView,
    input: &LayerStageInput<'_>,
    layer_index: u32,
    prepared: Option<&slicer_ir::PreparedRegionData>,
) -> SliceRegionView {
    let mut view = SliceRegionView::from_ir(region, z, held_claims);
    // Mirror the wasm host-to-guest boundary (`ir_to_wit_paint_value`):
    // `PaintValue::Custom` has no WIT counterpart and becomes `ToolIndex(0)`.
    view.set_variant_chain(normalize_host_variant_chain(&region.variant_chain));
    view.set_segment_annotations(normalize_host_segment_annotations(
        &region.segment_annotations,
    ));
    view.set_needs_support(prepared.map_or_else(
        || view.derive_needs_support(input.surface_classification),
        |data| data.needs_support,
    ));
    view.set_config(config);
    if let Some(data) = prepared {
        view.set_surface_group(data.surface_group.clone());
        view.set_overhang_quartile_polygons(data.overhang_quartile_polygons.clone());
        view.set_overhang_areas(data.overhang_areas.clone());
        view.set_overhang_band_width_mm(data.overhang_band_width_mm);
        view.set_prev_layer_boundary(data.prev_layer_boundary.clone());
    } else {
        populate_surface_classification_fields(
            &mut view,
            region,
            input.surface_classification,
            layer_index,
        );
    }
    view
}

/// Consume the call-local shared assembly built once before the native/WASM
/// split: selected source identities, current geometry, indexed config/claims
/// and own/donor perimeter association. Coloring grants remain host-local and
/// are supplied to the authored commit entry point; the SDK request envelope
/// carries no coloring authority.
pub(crate) fn build_native_layer_request_from_selection(
    stage_export: &'static str,
    layer_index: u32,
    input: &LayerStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    selection: &LayerSelection,
    transport: &crate::marshal::transport::LayerTransport<'_>,
    is_raft: bool,
) -> NativeLayerRequest {
    let _ = module; // Selection already owns the declared-key-filtered authority.
    let current_slice = input
        .slice
        .filter(|slice| slice.global_layer_index == layer_index);
    let layer_z = current_slice.map_or(0.0, |slice| slice.z);
    // Prepared perimeter-source annotations are indexed by the unfiltered
    // current projection; re-associate them by exact source identity so
    // membership filtering cannot shift an annotation onto another source.
    let current_projected = if stage_export == "Layer::Perimeters" {
        current_slice
            .map(super::perimeter_source_regions)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let selected_slice = slicer_ir::SliceIR {
        global_layer_index: layer_index,
        z: layer_z,
        regions: if stage_export == "Layer::Perimeters" {
            transport
                .perimeter_sources
                .iter()
                .map(|view| view.region.clone())
                .collect()
        } else {
            transport
                .models
                .iter()
                .map(|view| view.region.clone())
                .collect()
        },
        ..slicer_ir::SliceIR::default()
    };
    let selected_views = if stage_export == "Layer::Perimeters" {
        &transport.perimeter_sources
    } else {
        &transport.models
    };
    let mut views: Vec<SliceRegionView> = Vec::with_capacity(selected_views.len());
    for view in selected_views {
        let prepared_storage;
        let prepared: Option<&slicer_ir::PreparedRegionData> =
            if stage_export == "Layer::Perimeters" {
                prepared_storage = current_projected
                    .iter()
                    .position(|region| {
                        region.object_id == view.region.object_id
                            && region.region_id == view.region.region_id
                            && region.variant_chain == view.region.variant_chain
                    })
                    .and_then(|index| {
                        input
                            .prepared_perimeter_source_regions
                            .and_then(|data| data.get(index))
                            .cloned()
                    });
                prepared_storage.as_ref()
            } else {
                Some(&view.prepared)
            };
        views.push(native_slice_region_view(
            &view.region,
            layer_z,
            view.target.held_claims.clone(),
            (*view.target.config).clone(),
            input,
            layer_index,
            prepared,
        ));
    }
    for target in &transport.non_model_targets {
        match &target.source {
            LayerTargetSource::SupportCarrier {
                object_id,
                region_id,
                variant_chain,
                ..
            } => {
                // Carrier provenance (family/body/demand/anchor) stays on the
                // call-local support plan attached by finish_native_layer_request.
                // The empty slice view is its identity handle, not a model key;
                // the exact ordered plan chain rides that handle verbatim.
                let carrier = slicer_ir::SlicedRegion {
                    object_id: object_id.clone(),
                    region_id: *region_id,
                    variant_chain: variant_chain.clone(),
                    effective_layer_height: current_slice
                        .and_then(|slice| {
                            slice
                                .regions
                                .iter()
                                .find(|region| region.object_id == *object_id)
                        })
                        .map_or(0.0, |region| region.effective_layer_height),
                    ..slicer_ir::SlicedRegion::default()
                };
                views.push(native_slice_region_view(
                    &carrier,
                    layer_z,
                    target.held_claims.clone(),
                    (*selection.invocation_config).clone(),
                    input,
                    layer_index,
                    None,
                ));
            }
            LayerTargetSource::Raft { .. } | LayerTargetSource::AnchoredStage { .. } => {
                // Explicit non-region contexts use the request-wide invocation
                // config and paint/collection channels, never a model RegionKey.
            }
            LayerTargetSource::Model { .. } => {}
        }
    }
    // Without selected model views there is nothing to enrich from a slice;
    // retain the shared assembly's exact, ordered perimeter-only identities.
    let perimeter_regions = if matches!(
        stage_export,
        "Layer::InfillPostProcess" | "Layer::PathOptimization"
    ) && !transport.models.is_empty()
    {
        Some(native_transport_infill_postprocess_regions(
            &transport.models,
            selected_slice.z,
        ))
    } else {
        Some(native_transport_perimeter_regions(&transport.perimeters))
    };
    // The SDK carrier view is identity-only. Its selected provenance remains
    // on the paint plan, while analysis geometry comes from the current plan.
    let support_plan = transport.support_plan.map(|plan| {
        let mut projected = (*plan).clone();
        projected.entries = plan
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                for target in &transport.non_model_targets {
                    if let LayerTargetSource::SupportCarrier {
                        entry_index,
                        object_id,
                        region_id,
                        variant_chain,
                        family,
                        demand_ids,
                        body_ids,
                        provenance,
                        anchor_layer_index,
                    } = &target.source
                    {
                        if *entry_index == index
                            && entry.object_id == *object_id
                            && entry.region_id == *region_id
                            && entry.variant_chain == *variant_chain
                        {
                            let mut current = entry.clone();
                            current.family_id = family.clone();
                            current.demand_ids = demand_ids.clone();
                            current.body_ids = body_ids.clone();
                            current.provenance = provenance.clone();
                            current.anchor_layer_index = *anchor_layer_index;
                            return Some(current);
                        }
                    }
                }
                for view in &transport.models {
                    if view.key.global_layer_index == layer_index
                        && view.key.object_id == entry.object_id
                        && view.key.region_id == entry.region_id
                        && view.key.variant_chain == entry.variant_chain
                    {
                        return Some(entry.clone());
                    }
                }
                None
            })
            .collect();
        if !transport
            .non_model_targets
            .iter()
            .any(|target| matches!(target.source, LayerTargetSource::Raft { .. }))
        {
            projected.raft_plan = None;
        }
        std::sync::Arc::new(projected)
    });
    let selected_input = LayerStageInput {
        selection: Some(selection),
        mesh: std::sync::Arc::clone(&input.mesh),
        paint_regions: input.paint_regions,
        seam_plan: input.seam_plan.clone(),
        support_plan,
        region_map: input.region_map.clone(),
        slice: current_slice.map(|_| &selected_slice),
        perimeter: input.perimeter,
        layer_collection: input.layer_collection,
        surface_classification: input.surface_classification,
        prepared_regions: None,
        prepared_perimeter_source_regions: None,
        infill: input.infill,
        support: input.support,
    };
    finish_native_layer_request(
        stage_export,
        layer_index,
        &selected_input,
        &selection.invocation_config,
        is_raft,
        views,
        perimeter_regions,
    )
}

/// Selected perimeter views from the shared assembly: current own/donor
/// geometry when the exact source identity is present, and an explicit empty
/// view (indexed config, empty geometry) when it is not. Never a snapshot.
fn native_transport_perimeter_regions(
    perimeters: &[crate::marshal::transport::CurrentPerimeterView<'_>],
) -> Vec<PerimeterRegionView> {
    perimeters
        .iter()
        .map(|view| {
            let mut rendered = match view.region {
                Some(region) => native_perimeter_view(region),
                None => native_perimeter_view(&slicer_ir::PerimeterRegion {
                    object_id: view.origin.object_id.clone(),
                    region_id: view.origin.region_id,
                    variant_chain: view.origin.variant_chain.clone(),
                    ..slicer_ir::PerimeterRegion::default()
                }),
            };
            rendered.set_config((**view.config).clone());
            rendered
        })
        .collect()
}

/// `Layer::InfillPostProcess` views from the shared assembly: one per selected
/// source view, identity from the current slice region, walls/seams from its
/// exact own or explicitly authorized donor perimeter, partitions copied from
/// the current region, tool from the build-time source authority.
fn native_transport_infill_postprocess_regions(
    models: &[crate::marshal::transport::CurrentModelView<'_>],
    layer_z: f32,
) -> Vec<PerimeterRegionView> {
    models
        .iter()
        .map(|view| {
            let region = &view.region;
            let mut rendered = match view.perimeter {
                Some(perimeter) => native_perimeter_view(perimeter),
                None => PerimeterRegionView::default(),
            };
            // The view's identity is the slice region's, never the donor's.
            rendered.set_object_id(region.object_id.clone());
            rendered.set_region_id(region.region_id);
            rendered.set_variant_chain(normalize_host_variant_chain(&region.variant_chain));
            rendered.set_sparse_infill_area(region.sparse_infill_area.clone());
            rendered.set_top_solid_fill(region.top_solid_fill.clone());
            rendered.set_bottom_solid_fill(region.bottom_solid_fill.clone());
            // Packet 63: the same enrichment `set_enriched_fields` performs on
            // the legacy path — the internal-solid bucket and the four
            // SliceIR-sourced accessors must reach the selected path too.
            rendered.set_internal_solid_fill(region.internal_solid_fill.clone());
            rendered.set_bridge_areas(region.bridge_areas.clone());
            rendered.set_raft_fill(region.raft_fill.clone());
            rendered.set_z(layer_z);
            rendered.set_effective_layer_height(region.effective_layer_height);
            rendered.set_top_shell_index(region.top_shell_index);
            rendered.set_bottom_shell_index(region.bottom_shell_index);
            let tool = region
                .variant_chain
                .iter()
                .find_map(|(semantic, value)| match (semantic.as_str(), value) {
                    ("material", slicer_ir::PaintValue::ToolIndex(tool)) => Some(*tool),
                    _ => None,
                })
                .or(view.target.resolved_role_tool)
                .unwrap_or(0);
            rendered.set_tool_index(tool);
            rendered.set_wall_source_region_id(
                view.wall_source.as_ref().map(|origin| origin.region_id),
            );
            rendered.set_config((*view.target.config).clone());
            rendered
        })
        .collect()
}

/// Project only the module-facing copy to the existing guest SDK view. The
/// arena's wall geometry and metadata remain untouched.
/// `layer_glue_helpers` in `crates/slicer-macros/src/lib.rs` reconstructs absent
/// width profiles and candidate reasons, and resets point distance metadata.
/// The host's resolved-seam projection carries XYZ only. Mirror these existing
/// adapters rather than widening WIT or exposing extra native-only metadata.
fn native_perimeter_view(region: &slicer_ir::PerimeterRegion) -> PerimeterRegionView {
    let mut view = PerimeterRegionView::from_ir(region);
    let mut walls = region.walls.clone();
    for wall in &mut walls {
        wall.width_profile.widths = vec![0.4; wall.path.points.len()];
        for point in &mut wall.path.points {
            point.dist_to_top_mm = 0.0;
        }
        for flag in &mut wall.feature_flags {
            for value in flag.custom.values_mut() {
                if matches!(value, slicer_ir::PaintValue::Custom(_)) {
                    *value = slicer_ir::PaintValue::ToolIndex(0);
                }
            }
        }
    }
    view.set_wall_loops(walls);
    view.set_variant_chain(normalize_host_variant_chain(&region.variant_chain));
    view.set_seam_candidates(
        region
            .seam_candidates
            .iter()
            .map(|candidate| slicer_ir::SeamCandidate {
                position: slicer_ir::Point3WithWidth {
                    x: candidate.position.x,
                    y: candidate.position.y,
                    z: candidate.position.z,
                    width: 0.0,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                },
                score: candidate.score,
                reason: slicer_ir::SeamReason::Aligned,
            })
            .collect(),
    );
    view.set_resolved_seam(region.resolved_seam.clone().map(|mut seam| {
        seam.point.width = 0.0;
        seam.point.flow_factor = 1.0;
        seam.point.overhang_quartile = None;
        seam.point.dist_to_top_mm = 0.0;
        seam.point.overhang_distance_mm = None;
        seam
    }));
    view
}

fn build_native_layer_request_impl(
    stage_export: &'static str,
    layer_index: u32,
    input: &LayerStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    held_claims_map: &HashMap<(String, String), Vec<String>>,
    is_raft: bool,
    layer: Option<&slicer_ir::GlobalLayer>,
) -> NativeLayerRequest {
    // Match the WASM host context's (object, region) config table: only
    // eligible SliceIR identities with a RegionMap entry get an override.
    // Build once so perimeter-region access does not re-scan the whole slice.
    let config_by_region: HashMap<(String, u64), slicer_ir::ConfigView> =
        match (input.slice, input.region_map.as_deref()) {
            (Some(slice), Some(map)) => {
                let declared_keys = module.config_view.declared_keys().to_vec();
                slice
                    .regions
                    .iter()
                    .filter(|region| {
                        layer.is_none_or(|layer| {
                            crate::dispatch::module_receives_slice_region(
                                module.module_id,
                                module.claims,
                                layer,
                                region,
                            )
                        })
                    })
                    .filter_map(|region| {
                        let key = slicer_ir::RegionKey {
                            global_layer_index: layer_index,
                            object_id: region.object_id.clone(),
                            region_id: crate::selection::map_space_region_id(
                                region.region_id,
                                &region.variant_chain,
                            ),
                            variant_chain: region.variant_chain.clone(),
                        };
                        map.entries.get(&key).map(|_| {
                            (
                                (region.object_id.clone(), region.region_id),
                                native_region_config(map, &key, &declared_keys),
                            )
                        })
                    })
                    .collect()
            }
            _ => HashMap::new(),
        };
    // Ticket 19: support carriers for planned bodies with no slice geometry
    // on this layer (see `dispatch::support_carrier_regions`).
    let carriers: Vec<slicer_ir::SlicedRegion> = if stage_export == "Layer::Support" {
        crate::dispatch::support_carrier_regions(
            module.module_id,
            module.claims,
            layer_index,
            input.support_plan.as_deref(),
            input.slice,
            input.region_map.as_deref(),
        )
    } else {
        Vec::new()
    };
    let regions = input
        .slice
        .map(|slice| {
            let projected;
            let regions = if stage_export == "Layer::Perimeters" {
                projected = super::perimeter_source_regions(slice);
                projected.as_slice()
            } else {
                slice.regions.as_slice()
            };
            let region_count = regions.len();
            regions
                .iter()
                .enumerate()
                .chain(
                    carriers
                        .iter()
                        .enumerate()
                        .map(move |(i, region)| (region_count + i, region)),
                )
                .filter(|(index, region)| {
                    if *index >= region_count {
                        return true; // synthetic support carriers bypass the slice-region gate
                    }
                    layer.is_none_or(|layer| {
                        region.region_id != slicer_ir::MODIFIER_FOOTPRINT_REGION_ID
                            && crate::dispatch::module_receives_slice_region(
                                module.module_id,
                                module.claims,
                                layer,
                                region,
                            )
                    })
                })
                .map(|(index, region)| {
                    let prepared = if stage_export == "Layer::Perimeters" {
                        input
                            .prepared_perimeter_source_regions
                            .and_then(|data| data.get(index))
                    } else {
                        input.prepared_regions.and_then(|data| data.get(index))
                    };
                    native_slice_region_view(
                        region,
                        slice.z,
                        held_claims_map
                            .get(&(region.object_id.clone(), region.region_id.to_string()))
                            .cloned()
                            .unwrap_or_default(),
                        config_by_region
                            .get(&(region.object_id.clone(), region.region_id))
                            .cloned()
                            .unwrap_or_else(|| (*module.config_view).clone()),
                        input,
                        slice.global_layer_index,
                        prepared,
                    )
                })
                .collect()
        })
        .unwrap_or_default();

    // Direct callers retain their legacy raw-id config lookup. The selection
    // path supplies full-origin authority to the same perimeter marshaller.
    let config_for = |origin: &OriginId| {
        config_by_region
            .get(&(origin.object_id.clone(), origin.region_id))
            .cloned()
    };
    let perimeter_regions = native_layer_perimeter_regions(
        stage_export,
        input,
        layer_index,
        &config_for,
        &module.config_view,
        None,
    );
    finish_native_layer_request(
        stage_export,
        layer_index,
        input,
        &module.config_view,
        is_raft,
        regions,
        perimeter_regions,
    )
}

fn native_layer_perimeter_regions(
    stage_export: &str,
    input: &LayerStageInput<'_>,
    layer_index: u32,
    config_for: &dyn Fn(&OriginId) -> Option<slicer_ir::ConfigView>,
    fallback_config: &slicer_ir::ConfigView,
    selection: Option<&LayerSelection>,
) -> Option<Vec<PerimeterRegionView>> {
    // Mirror the wasm leg (`push_perimeter_regions`): a layer with no committed
    // `PerimeterIR` yields an empty region list, never `None`. The postprocess
    // native entries (`run_wall_postprocess` / `run_infill_postprocess` /
    // `run_path_optimization`) require `perimeter_regions` to be `Some`; the
    // wasm leg tolerates a missing perimeter by pushing zero regions, so the
    // native leg must too (native/wasm leg parity, cf. 9685cd03).
    //
    // `Layer::InfillPostProcess` and `Layer::PathOptimization` are the stages
    // whose perimeter views must be enriched from the arena's partitioned
    // `SliceIR` (ticket 47; native/wasm leg parity for
    // `push_infill_postprocess_regions`): the four role partitions,
    // `raft_fill`, `tool_index` and `wall_source_region_id` live only on the
    // `SliceIR` regions, and the infill linker's `RoleBoundaries::is_partitioned`
    // / path optimization's `reduce_infill_retraction` sparse-infill check are
    // unreachable without them.
    let mut regions = if matches!(
        stage_export,
        "Layer::InfillPostProcess" | "Layer::PathOptimization"
    ) {
        native_infill_postprocess_regions(
            input,
            layer_index,
            config_for,
            fallback_config,
            selection,
        )
    } else {
        input
            .perimeter
            .map(|perimeter| {
                perimeter
                    .regions
                    .iter()
                    .filter(|region| {
                        selection.is_none_or(|selection| {
                            perimeter.global_layer_index == layer_index
                                && selection
                                    .perimeter_configs
                                    .contains_key(&native_region_origin(
                                        &region.object_id,
                                        region.region_id,
                                        &region.variant_chain,
                                    ))
                        })
                    })
                    .map(|region| {
                        let mut view = native_perimeter_view(region);
                        // WASM's perimeter accessor uses the same SliceIR-derived
                        // table, falling back for perimeter-only identities.
                        let origin = if selection.is_some() {
                            native_region_origin(
                                &region.object_id,
                                region.region_id,
                                &region.variant_chain,
                            )
                        } else {
                            OriginId {
                                object_id: region.object_id.clone(),
                                region_id: region.region_id,
                                variant_chain: region.variant_chain.clone(),
                            }
                        };
                        view.set_config(
                            config_for(&origin).unwrap_or_else(|| fallback_config.clone()),
                        );
                        view
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    if let Some(selection) = selection {
        // No geometry or prepared fields are cached in the selection. Missing
        // selected perimeter identities receive an explicitly empty SDK view.
        for (origin, config) in &selection.perimeter_configs {
            let present = if matches!(
                stage_export,
                "Layer::InfillPostProcess" | "Layer::PathOptimization"
            ) && input.slice.is_some()
            {
                input.slice.is_some_and(|slice| {
                    slice.global_layer_index == layer_index
                        && slice.regions.iter().any(|region| {
                            native_region_origin(
                                &region.object_id,
                                region.region_id,
                                &region.variant_chain,
                            ) == *origin
                        })
                })
            } else {
                input.perimeter.is_some_and(|perimeter| {
                    perimeter.global_layer_index == layer_index
                        && perimeter.regions.iter().any(|region| {
                            native_region_origin(
                                &region.object_id,
                                region.region_id,
                                &region.variant_chain,
                            ) == *origin
                        })
                })
            };
            if !present {
                let identity = input
                    .slice
                    .filter(|slice| slice.global_layer_index == layer_index)
                    .and_then(|slice| {
                        slice.regions.iter().find(|region| {
                            native_region_origin(
                                &region.object_id,
                                region.region_id,
                                &region.variant_chain,
                            ) == *origin
                        })
                    })
                    .or_else(|| {
                        selection.slice_regions.iter().find(|region| {
                            native_region_origin(
                                &region.object_id,
                                region.region_id,
                                &region.variant_chain,
                            ) == *origin
                        })
                    });
                let empty = slicer_ir::PerimeterRegion {
                    object_id: origin.object_id.clone(),
                    region_id: identity.map_or(origin.region_id, |region| region.region_id),
                    variant_chain: origin.variant_chain.clone(),
                    ..slicer_ir::PerimeterRegion::default()
                };
                let mut view = native_perimeter_view(&empty);
                view.set_config((**config).clone());
                regions.push(view);
            }
        }
    }
    Some(regions)
}

fn finish_native_layer_request(
    stage_export: &'static str,
    layer_index: u32,
    input: &LayerStageInput<'_>,
    config: &slicer_ir::ConfigView,
    is_raft: bool,
    regions: Vec<SliceRegionView>,
    perimeter_regions: Option<Vec<PerimeterRegionView>>,
) -> NativeLayerRequest {
    let mut paint = input
        .paint_regions
        .as_ref()
        .map(|_| PaintRegionLayerView::with_paint_regions(layer_index, std::sync::Arc::new(())))
        .unwrap_or_else(|| PaintRegionLayerView::new(layer_index));
    paint = paint.with_is_raft(is_raft);
    // Mirror the wasm leg's paint-view construction. `dispatch_layer_call`
    // indexes the committed `SupportPlanIR` into `PaintRegionLayerData` via
    // `build_paint_layer_data_with_plan` for exactly two stages (`Layer::Infill`
    // and `Layer::Support`); the guest shim then rebuilds an SDK
    // `PaintRegionLayerView` with `with_support_plan`. Until this call the
    // native leg handed the module a plan-less view, so any renderer that keys
    // off `support_plan_entries_for` (traditional-support and
    // tree-support-family, since packet 222 removed their plan-less fallback)
    // emitted nothing and `commit_native_layer_response` returned `Ok(None)`.
    if matches!(
        stage_export,
        "Layer::Infill" | "Layer::Support" | "Layer::SupportPostProcess"
    ) {
        let plan = input
            .support_plan
            .as_ref()
            .map(|plan| {
                let mut normalized = (**plan).clone();
                for entry in &mut normalized.entries {
                    entry.variant_chain = normalize_host_variant_chain(&entry.variant_chain);
                }
                std::sync::Arc::new(normalized)
            })
            .unwrap_or_default();
        paint = paint.with_support_plan(plan);
    }
    // `build_layer_support_glue` (crates/slicer-macros) attaches a SliceIR
    // rebuilt from the region views on the support stage only, so that
    // `paint_policy_for` can surface enforcer/blocker annotations. Same scope
    // here: attaching it unconditionally would give native stages a view the
    // wasm leg does not have.
    if stage_export == "Layer::Support" {
        if let Some(slice) = input.slice {
            let mut normalized = slice.clone();
            for region in &mut normalized.regions {
                region.variant_chain = normalize_host_variant_chain(&region.variant_chain);
                region.segment_annotations =
                    normalize_host_segment_annotations(&region.segment_annotations);
            }
            paint = paint.with_slice_ir(std::sync::Arc::new(normalized));
        }
    }

    // Ticket 47 (second projection): the two builder-consuming stages get the
    // staged ordered-entities snapshot exactly as the WASM leg's
    // `push_layer_collection_builder` snapshot carries it
    // (`crate::dispatch::project_ordered_entities_from`), so the native
    // module's `get_ordered_entities` sees the same content its WASM twin
    // would. Every other stage's WIT world does not carry the builder.
    let ordered_entities = if matches!(
        stage_export,
        "Layer::PathOptimization" | "Layer::AnchoredEvents"
    ) {
        crate::dispatch::project_ordered_entities_from(input.layer_collection)
            .into_iter()
            .map(crate::marshal::native::ordered_entity_to_sdk_view)
            .collect()
    } else {
        Vec::new()
    };

    NativeLayerRequest {
        layer_index,
        regions,
        perimeter_regions,
        paint: Some(paint),
        prior_infill: input.infill.map(|infill| {
            infill
                .regions
                .iter()
                .map(|region| {
                    let mut normalized = region.clone();
                    normalized.variant_chain = normalize_host_variant_chain(&region.variant_chain);
                    normalized
                })
                .collect()
        }),
        prior_support: input.support.map(|support| {
            support
                .entries
                .iter()
                .map(|entry| {
                    let mut normalized = entry.clone();
                    normalized.variant_chain = normalize_host_variant_chain(&entry.variant_chain);
                    normalized
                })
                .collect()
        }),
        config: config.clone(),
        stage_export,
        ordered_entities,
    }
}

/// Convert the host-local `OrderedEntityView` projection into the SDK's
/// `OrderedEntityView` — the same content the WASM seam's
/// `get_ordered_entities` returns (region-key variant-chain flattened to
/// empty by the WIT record, endpoint distance-to-top reset by the guest SDK
/// adapter).
pub fn ordered_entity_to_sdk_view(
    mut view: crate::dispatch::OrderedEntityView,
) -> slicer_sdk::views::OrderedEntityView {
    view.region_key.variant_chain.clear();
    view.start_point.dist_to_top_mm = 0.0;
    view.end_point.dist_to_top_mm = 0.0;
    slicer_sdk::views::OrderedEntityView {
        original_index: view.original_index,
        tool_index: view.tool_index,
        region_key: view.region_key,
        role: view.role,
        start_point: view.start_point,
        end_point: view.end_point,
        point_count: view.point_count,
        order_lock: view.order_lock,
    }
}

/// Native-transport mirror of the WASM leg's `push_infill_postprocess_regions`
/// (`crate::dispatch`): the `Layer::InfillPostProcess` perimeter views, one per
/// `SliceIR` region, enriched with the four partitioned fill polygons +
/// `raft_fill` copied verbatim from the slice region, wall geometry from the
/// region's own `PerimeterIR` entry (else the `wall_source_region_id` base
/// region's entry — shared walls), the host-resolved tool index, and the
/// wall-source id. A virtual view without any `PerimeterIR` entry carries empty
/// walls and no seam data; the view's identity is always the slice region's.
///
/// Fallbacks mirror the WASM leg exactly: no `PerimeterIR` → empty region list
/// (not `None`); missing `SliceIR` → the legacy `PerimeterIR`-driven views
/// (ADR-0028 fields default empty). Config is applied here by the caller's
/// full-origin config resolver (the direct wrapper retains its legacy table;
/// the wasm leg's
/// `config` accessor resolves the identical table with the identical
/// object-level fallback), so the postprocess config contract is unaffected by
/// this projection.
///
/// Deliberately NOT shared code with the wasm leg: that one operates on WIT
/// data inside a `wasmtime::Store`, this one on SDK views over IR directly.
/// Actual SDK transport parity is pinned by `sdk_view_transport_parity_tdd`
/// (`crates/slicer-wasm-host/tests/contract/sdk_view_transport_parity_tdd.rs`).
///
/// Donor metadata is projected through `native_perimeter_view`, matching the
/// generated guest SDK adapter without mutating the committed donor IR.
fn native_infill_postprocess_regions(
    input: &LayerStageInput<'_>,
    layer_index: u32,
    config_for: &dyn Fn(&OriginId) -> Option<slicer_ir::ConfigView>,
    fallback_config: &slicer_ir::ConfigView,
    selection: Option<&LayerSelection>,
) -> Vec<PerimeterRegionView> {
    use crate::dispatch::{
        perimeter_region_index, resolve_region_tool_index_with_selection, selected_model_target,
        wall_source_region_id,
    };

    #[allow(clippy::too_many_arguments)]
    fn set_enriched_fields(
        view: &mut PerimeterRegionView,
        region: &slicer_ir::SlicedRegion,
        region_map: Option<&slicer_ir::RegionMapIR>,
        layer_index: u32,
        layer_z: f32,
        wall_source: Option<slicer_ir::RegionId>,
        selection: Option<&LayerSelection>,
    ) {
        // The view's identity is the slice region's, not the wall donor's.
        view.set_object_id(region.object_id.clone());
        view.set_region_id(region.region_id);
        // Mirror the wasm view seam's observable variant chain: WIT carries no
        // `Custom` paint value, so a WASM module observes `ToolIndex(0)`
        // (`ir_to_wit_paint_value` + the glue's reverse adapter); a native
        // module must not observe more.
        view.set_variant_chain(normalize_host_variant_chain(&region.variant_chain));
        view.set_sparse_infill_area(region.sparse_infill_area.clone());
        view.set_top_solid_fill(region.top_solid_fill.clone());
        view.set_bottom_solid_fill(region.bottom_solid_fill.clone());
        // Packet 63: the internal-solid bucket was never copied on this leg,
        // so it was always empty natively while the WASM leg carried it.
        view.set_internal_solid_fill(region.internal_solid_fill.clone());
        view.set_bridge_areas(region.bridge_areas.clone());
        view.set_raft_fill(region.raft_fill.clone());
        // Packet 63 accessors. `z` has no `SlicedRegion` field: it is the
        // current layer's `SliceIR.z`, the same expression the native
        // layer-request builder computes for `layer_z`.
        view.set_z(layer_z);
        view.set_effective_layer_height(region.effective_layer_height);
        view.set_top_shell_index(region.top_shell_index);
        view.set_bottom_shell_index(region.bottom_shell_index);
        // Indexed calls use build-time host tool authority; only legacy calls read the map.
        view.set_tool_index(resolve_region_tool_index_with_selection(
            &region.variant_chain,
            region_map,
            layer_index,
            &region.object_id,
            region.region_id,
            selection,
        ));
        view.set_wall_source_region_id(wall_source);
    }

    let empty_perimeter = slicer_ir::PerimeterIR {
        global_layer_index: layer_index,
        ..slicer_ir::PerimeterIR::default()
    };
    let perimeter = match input.perimeter {
        Some(perimeter) => perimeter,
        None if selection.is_some() => &empty_perimeter,
        None => return Vec::new(),
    };
    if selection.is_some() && perimeter.global_layer_index != layer_index {
        return Vec::new();
    }
    // Defensive fallback: without a SliceIR there is nothing to enrich from —
    // keep the legacy PerimeterIR-driven views (fields default empty/0/None).
    let Some(slice) = input.slice else {
        return perimeter
            .regions
            .iter()
            .filter(|region| {
                selection.is_none_or(|selection| {
                    selection
                        .perimeter_configs
                        .contains_key(&native_region_origin(
                            &region.object_id,
                            region.region_id,
                            &region.variant_chain,
                        ))
                })
            })
            .map(|region| {
                let mut view = native_perimeter_view(region);
                let origin = if selection.is_some() {
                    native_region_origin(&region.object_id, region.region_id, &region.variant_chain)
                } else {
                    OriginId {
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    }
                };
                view.set_config(config_for(&origin).unwrap_or_else(|| fallback_config.clone()));
                view
            })
            .collect();
    };

    let perim_index = perimeter_region_index(perimeter);
    let full_perim_index: HashMap<_, _> = if selection.is_some() {
        perimeter
            .regions
            .iter()
            .map(|region| {
                (
                    native_region_origin(
                        &region.object_id,
                        region.region_id,
                        &region.variant_chain,
                    ),
                    region,
                )
            })
            .collect()
    } else {
        HashMap::new()
    };
    slice
        .regions
        .iter()
        .filter(|region| {
            selection.is_none_or(|selection| {
                slice.global_layer_index == layer_index
                    && selected_model_target(
                        selection,
                        &native_region_origin(
                            &region.object_id,
                            region.region_id,
                            &region.variant_chain,
                        ),
                    )
                    .is_some()
            })
        })
        .map(|region| {
            let origin = if selection.is_some() {
                native_region_origin(&region.object_id, region.region_id, &region.variant_chain)
            } else {
                OriginId {
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: region.variant_chain.clone(),
                }
            };
            let own_entry = if selection.is_some() {
                full_perim_index.get(&origin).copied()
            } else {
                perim_index
                    .get(&(&region.object_id, region.region_id))
                    .copied()
            };
            let wall_source = wall_source_region_id(own_entry.is_some(), region);
            // Wall donor: own entry, else the base region's entry (shared walls).
            let donor = own_entry.or_else(|| {
                wall_source.and_then(|base| {
                    if selection.is_some() {
                        let source =
                            native_region_origin(&region.object_id, base, &region.variant_chain);
                        full_perim_index.get(&source).copied()
                    } else {
                        perim_index.get(&(&region.object_id, base)).copied()
                    }
                })
            });
            let mut view = match donor {
                Some(p) => native_perimeter_view(p),
                None => PerimeterRegionView::default(),
            };
            let layer_z = input
                .slice
                .filter(|slice| slice.global_layer_index == layer_index)
                .map_or(0.0, |slice| slice.z);
            set_enriched_fields(
                &mut view,
                region,
                input.region_map.as_deref(),
                layer_index,
                layer_z,
                wall_source,
                selection,
            );
            let config = if let Some(selection) = selection {
                // Membership filtering above established exact target authority.
                (*selected_model_target(selection, &origin)
                    .expect("selected model target")
                    .config)
                    .clone()
            } else {
                config_for(&origin).unwrap_or_else(|| fallback_config.clone())
            };
            view.set_config(config);
            view
        })
        .collect()
}

/// Project the host-owned `SupportAnalysisIR` onto the SDK's read-only view.
///
/// Shared by the native dispatch path and by host-side consumers that want
/// the SDK's territory helpers (`SupportAnalysisView::territory_partition`)
/// over the committed IR without re-implementing the projection.
pub fn support_analysis_view_from_ir(
    analysis: &slicer_ir::SupportAnalysisIR,
) -> SupportAnalysisView {
    let mut candidates: Vec<_> = analysis
        .candidates
        .iter()
        .map(
            |candidate| slicer_sdk::prepass_types::SupportAnalysisCandidate {
                id: candidate.id,
                geometry: candidate.geometry.clone(),
                object_id: candidate.source.object_id.clone(),
                region_id: candidate.source.region_id.to_string(),
                global_layer_index: candidate.source.global_layer_index,
                z_units: candidate.source.z_units,
                // Full SOURCE origin: the exact ordered chain crosses the SDK
                // boundary with `Custom` normalized to `ToolIndex(0)` to match WASM.
                variant_chain: normalize_host_variant_chain(&candidate.source.variant_chain),
                enforced: candidate.enforced,
                blocked: candidate.blocked,
            },
        )
        .collect();
    candidates.sort_by_key(|candidate| {
        (
            candidate.global_layer_index,
            candidate.object_id.clone(),
            candidate.region_id.clone(),
            candidate.id,
        )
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
            .map(
                |(key, polygons)| slicer_sdk::prepass_types::SupportAnalysisGeometryEntry {
                    global_support_layer_index: key.global_support_layer_index,
                    object_id: key.object_id.clone(),
                    region_id: key.region_id.to_string(),
                    // The chain distinguishes sibling origins even though the
                    // polygons remain object-wide.
                    variant_chain: normalize_host_variant_chain(&key.variant_chain),
                    polygons: polygons.clone(),
                },
            )
            .collect::<Vec<_>>()
    };
    let mut print_plane_occupancy: Vec<_> = analysis
        .print_plane_occupancy
        .iter()
        .map(
            |entry| slicer_sdk::prepass_types::SupportAnalysisPlaneEntry {
                global_support_layer_index: entry.global_support_layer_index,
                object_id: entry.object_id.clone(),
                polygons: entry.polygons.clone(),
            },
        )
        .collect();
    print_plane_occupancy.sort_by(|left, right| {
        left.global_support_layer_index
            .cmp(&right.global_support_layer_index)
            .then_with(|| left.object_id.cmp(&right.object_id))
    });
    SupportAnalysisView {
        candidates,
        model_occupancy: project_geometry(&analysis.model_occupancy),
        print_plane_occupancy,
        termination_surfaces: project_geometry(&analysis.termination_surfaces),
        shared_settings: analysis
            .shared_settings
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        baseline_feasible_envelope: analysis.baseline_feasible_envelope.clone(),
        family_assignments: analysis
            .family_assignments
            .iter()
            .map(|(key, family_id)| {
                slicer_sdk::prepass_types::SupportFamilyAssignment {
                    object_id: key.object_id.clone(),
                    region_id: key.region_id.to_string(),
                    // Keyed by `SupportSourceKey`: chain-differing regions get
                    // independent assignments, never a pair-only match.
                    variant_chain: normalize_host_variant_chain(&key.variant_chain),
                    family_id: family_id.clone(),
                }
            })
            .collect(),
        support_territory: project_geometry(&analysis.support_territory),
    }
}

/// Build the unified native prepass envelope.  The selected stage consumes only
/// the corresponding optional field, matching the SDK envelope contract.
pub fn build_native_prepass_request(
    stage_export: &'static str,
    input: &PrepassStageInput<'_>,
    module: &CompiledModuleLive<'_>,
) -> NativePrepassRequest {
    let mesh_objects: Vec<MeshObjectView> = input
        .mesh
        .objects
        .iter()
        .map(|mesh| MeshObjectView {
            object_id: mesh.id.clone(),
            vertices: mesh.mesh.vertices.iter().map(|v| [v.x, v.y, v.z]).collect(),
            triangles: mesh
                .mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|v| [v[0], v[1], v[2]])
                .collect(),
            paint_layers: mesh
                .paint_data
                .as_ref()
                .map(native_paint_layers)
                .unwrap_or_default(),
        })
        .collect();
    let paint_objects = input
        .mesh
        .objects
        .iter()
        .map(
            |mesh| slicer_sdk::prepass_types::PaintSegmentationObjectView {
                object_id: mesh.id.clone(),
                vertices: mesh.mesh.vertices.iter().map(|v| [v.x, v.y, v.z]).collect(),
                triangles: mesh
                    .mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|v| [v[0], v[1], v[2]])
                    .collect(),
                paint_layers: mesh
                    .paint_data
                    .as_ref()
                    .map(native_paint_layers)
                    .unwrap_or_default(),
                transform_matrix: [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ],
                participating_layer_indices: input
                    .layer_plan
                    .as_deref()
                    .and_then(|plan| plan.object_participation.get(&mesh.id))
                    .map(|refs| {
                        refs.iter()
                            .map(|reference| reference.global_layer_index)
                            .collect()
                    })
                    .unwrap_or_default(),
            },
        )
        .collect();
    let layer_plan = input.layer_plan.as_deref().map(|plan| LayerPlanView {
        layers: plan
            .global_layers
            .iter()
            .map(|layer| slicer_sdk::prepass_types::LayerPlanViewEntry {
                global_layer_index: layer.index,
                z: layer.z,
                effective_layer_height: canonical_effective_layer_height(plan, layer.index),
            })
            .collect(),
    });
    let region_segmentation = input.region_map.as_deref().map(|map| {
        // Enumerate the authoritative committed SOURCE origins, never map
        // bases; one row per full origin in committed order, no sort/dedup.
        let slices: &[slicer_ir::SliceIR] = input.slice_ir.as_deref().map_or(&[], Vec::as_slice);
        let mut grouped: Vec<((u32, String), Vec<&slicer_ir::SlicedRegion>)> = Vec::new();
        for slice in slices {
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
        let entries: Vec<slicer_sdk::prepass_types::RegionSegmentationViewEntry> = grouped
            .into_iter()
            .map(|((layer_index, object_id), origins)| {
                slicer_sdk::prepass_types::RegionSegmentationViewEntry {
                    object_id,
                    layer_index,
                    region_origins: origins
                        .iter()
                        .map(|region| slicer_sdk::prepass_types::RegionSourceOrigin {
                            region_id: region.region_id.to_string(),
                            variant_chain: normalize_host_variant_chain(&region.variant_chain),
                        })
                        .collect(),
                }
            })
            .collect();
        let mut region_support_configs = Vec::new();
        for slice in slices {
            for region in &slice.regions {
                // Exact source-to-map address; never a map base or sibling id.
                let address = crate::selection::region_map_key_for_sliced_region(
                    slice.global_layer_index,
                    region,
                );
                let (support_family, support_type) = match map.entries.get(&address) {
                    Some(plan) => {
                        let config = map.config_for_raw(plan.config).to_config_map();
                        let string_value = |name: &str| match config.get(name) {
                            Some(slicer_ir::ConfigValue::String(value)) => Some(value.clone()),
                            _ => None,
                        };
                        (string_value("support_family"), string_value("support_type"))
                    }
                    None => (None, None),
                };
                region_support_configs.push(slicer_sdk::prepass_types::RegionSupportConfig {
                    object_id: region.object_id.clone(),
                    layer_index: slice.global_layer_index,
                    region_id: region.region_id.to_string(),
                    variant_chain: normalize_host_variant_chain(&region.variant_chain),
                    support_family,
                    support_type,
                });
            }
        }
        RegionSegmentationView {
            entries,
            region_support_configs,
        }
    });
    let support_geometry = input.support_geometry.as_deref().map(|geometry| {
        // One row per full SOURCE origin; sort by complete identity so
        // HashMap order cannot leak out and chain-differing origins stay
        // distinct.
        let mut ordered: Vec<_> = geometry.entries.iter().collect();
        ordered.sort_by(|(left, _), (right, _)| {
            left.global_support_layer_index
                .cmp(&right.global_support_layer_index)
                .then_with(|| left.object_id.cmp(&right.object_id))
                .then_with(|| left.region_id.cmp(&right.region_id))
                .then_with(|| left.variant_chain.cmp(&right.variant_chain))
        });
        SupportGeometryView {
            entries: ordered
                .into_iter()
                .map(
                    |(key, polygons)| slicer_sdk::prepass_types::SupportGeometryViewEntry {
                        global_support_layer_index: key.global_support_layer_index,
                        object_id: key.object_id.clone(),
                        region_id: key.region_id.to_string(),
                        variant_chain: normalize_host_variant_chain(&key.variant_chain),
                        outlines: polygons.clone(),
                    },
                )
                .collect(),
        }
    });
    let support_analysis = input
        .support_analysis
        .as_deref()
        .map(support_analysis_view_from_ir);
    let seam_regions =
        input
            .slice_ir
            .as_deref()
            .map(|slices| slicer_sdk::prepass_types::SeamPlanningView {
                regions: slices
                    .iter()
                    .flat_map(|slice| {
                        slice.regions.iter().map(|region| {
                            slicer_sdk::prepass_types::SeamPlanningRegionInput {
                                global_layer_index: slice.global_layer_index,
                                object_id: region.object_id.clone(),
                                region_id: region.region_id.to_string(),
                                variant_chain: normalize_host_variant_chain(&region.variant_chain),
                                z: slice.z,
                                height: region.effective_layer_height,
                                ex_polygons: region.polygons.clone(),
                                segment_annotations: normalize_host_segment_annotations(
                                    &region.segment_annotations,
                                )
                                .into_iter()
                                .collect(),
                                scoring_width: 0.4,
                            }
                        })
                    })
                    .collect(),
            });
    // Same whole-print order, paint normalisation and per-region config
    // projection as the WASM leg's `project_slice_postprocess_view`.
    let slice_regions = input.slice_ir.as_deref().map(|slices| {
        let region_configs = crate::marshal::in_::project_slice_postprocess_region_configs(
            slices,
            input.region_map.as_deref(),
            module.config_view.declared_keys(),
        );
        let regions = crate::marshal::in_::slice_postprocess_region_order(slices)
            .into_iter()
            .map(
                |(slice, region)| slicer_sdk::prepass_types::SlicePostProcessRegionInput {
                    key: slicer_ir::RegionKey {
                        global_layer_index: slice.global_layer_index,
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: normalize_host_variant_chain(&region.variant_chain),
                    },
                    z: slice.z,
                    polygons: region.polygons.clone(),
                    infill_areas: region.infill_areas.clone(),
                    uncompensated_polygons: region.uncompensated_polygons.clone(),
                },
            )
            .collect();
        slicer_sdk::prepass_types::SlicePostProcessView {
            regions,
            region_configs,
        }
    });
    NativePrepassRequest {
        mesh_objects: Some(mesh_objects),
        object_ids: Some(
            input
                .mesh
                .objects
                .iter()
                .map(|mesh| mesh.id.clone())
                .collect(),
        ),
        layer_plan,
        region_segmentation,
        support_analysis,
        support_geometry,
        // Unlike the mesh-analysis view, paint segmentation needs the richer
        // object view: facet paint, identity transform, and layer participation.
        paint_objects: Some(paint_objects),
        seam_regions,
        slice_regions,
        config: (*module.config_view).clone(),
        stage_export,
    }
}

/// Commit a native prepass response using the same stage-selected IR outputs as WASM.
pub fn commit_native_prepass_response(
    response: &NativePrepassResponse,
    stage_export: &str,
) -> Result<slicer_core::PrepassStageOutput, String> {
    commit_native_prepass_response_with_inputs(response, stage_export, None, None, None)
}

/// Commit a native prepass response while retaining the per-region config from
/// the already committed plan or region map. Native layer proposals do not
/// carry this host-only field themselves.
pub fn commit_native_prepass_response_with_inputs(
    response: &NativePrepassResponse,
    stage_export: &str,
    input_layer_plan: Option<&slicer_ir::LayerPlanIR>,
    region_map: Option<&slicer_ir::RegionMapIR>,
    module_config: Option<&slicer_ir::ConfigView>,
) -> Result<slicer_core::PrepassStageOutput, String> {
    use std::sync::Arc;
    match stage_export {
        "PrePass::LayerPlanning" => {
            let Some(output) = response.layer_plan.as_ref() else {
                return Err(
                    "native prepass response missing layer-plan output for stage PrePass::LayerPlanning"
                        .to_string(),
                );
            };
            let mut global_layers = Vec::new();
            let mut participation: std::collections::HashMap<
                String,
                Vec<slicer_ir::ObjectLayerRef>,
            > = std::collections::HashMap::new();
            for (index, proposal) in output.layers().iter().enumerate() {
                let active_regions: Result<Vec<_>, String> = proposal
                    .active_regions
                    .iter()
                    .map(|region| {
                        let region_id = region
                            .region_id
                            .parse()
                            .map_err(|e| format!("invalid region id: {e}"))?;
                        let resolved_config = input_layer_plan
                            .and_then(|plan| plan.global_layers.get(index))
                            .and_then(|layer| {
                                layer.active_regions.iter().find(|candidate| {
                                    candidate.object_id == region.object_id
                                        && candidate.region_id == region_id
                                })
                            })
                            .map(|candidate| candidate.resolved_config.clone())
                            .or_else(|| {
                                region_map.and_then(|map| {
                                    map.entries.iter().find_map(|(key, _)| {
                                        (key.global_layer_index == index as u32
                                            && key.object_id == region.object_id
                                            && key.region_id == region_id)
                                            .then(|| map.config_for(key).clone())
                                    })
                                })
                            })
                            .unwrap_or_else(|| {
                                let mut config = slicer_ir::ResolvedConfig::default();
                                if let Some(slicer_ir::ConfigValue::String(value)) =
                                    module_config.and_then(|view| view.get("support_type"))
                                {
                                    config.extensions.insert(
                                        "support_type".to_string(),
                                        slicer_ir::ConfigValue::String(value.clone()),
                                    );
                                }
                                config
                            });
                        Ok(slicer_ir::ActiveRegion {
                            object_id: region.object_id.clone(),
                            region_id,
                            resolved_config,
                            effective_layer_height: region.effective_layer_height,
                            is_catchup_layer: region.is_catchup,
                            catchup_z_bottom: region.catchup_z_bottom,
                            ..Default::default()
                        })
                    })
                    .collect();
                let active_regions = active_regions?;
                for region in &proposal.active_regions {
                    let obj_refs = participation.entry(region.object_id.clone()).or_default();
                    let already_referenced = obj_refs
                        .iter()
                        .any(|r| r.global_layer_index == index as u32);
                    if !already_referenced {
                        obj_refs.push(slicer_ir::ObjectLayerRef {
                            local_layer_index: obj_refs.len() as u32,
                            global_layer_index: index as u32,
                            effective_layer_height: region.effective_layer_height,
                        });
                    }
                }
                global_layers.push(slicer_ir::GlobalLayer {
                    index: index as u32,
                    z: proposal.z,
                    active_regions,
                    is_raft: proposal.is_raft,
                    is_sync_layer: proposal.is_sync_layer,
                    ..Default::default()
                });
            }
            crate::marshal::in_::validate_raft_prefix_contiguity(
                &global_layers.iter().map(|l| l.is_raft).collect::<Vec<_>>(),
            )?;
            Ok(slicer_core::PrepassStageOutput::LayerPlan(Arc::new(
                slicer_ir::LayerPlanIR {
                    global_layers,
                    object_participation: participation,
                    ..Default::default()
                },
            )))
        }
        "PrePass::SeamPlanning" => {
            let Some(output) = response.seam_planning.as_ref() else {
                return Err(
                    "native prepass response missing seam-planning output for stage PrePass::SeamPlanning"
                        .to_string(),
                );
            };
            Ok(slicer_core::PrepassStageOutput::SeamPlan(Arc::new(
                slicer_ir::SeamPlanIR {
                    entries: output
                        .entries()
                        .iter()
                        .map(|entry| -> Result<_, String> {
                            Ok(slicer_ir::SeamPlanEntry {
                                region_key: slicer_ir::RegionKey {
                                    global_layer_index: entry.global_layer_index,
                                    object_id: entry.object_id.clone(),
                                    region_id: entry.region_id.parse().map_err(|e| {
                                        format!("invalid seam region id '{}': {e}", entry.region_id)
                                    })?,
                                    variant_chain: entry.variant_chain.clone(),
                                },
                                chosen_candidate: slicer_ir::SeamPosition {
                                    point: entry.chosen_position,
                                    wall_index: entry.chosen_wall_index,
                                },
                                scored_candidates: entry
                                    .scored_candidates
                                    .iter()
                                    .map(|candidate| slicer_ir::ScoredSeamCandidate {
                                        position: candidate.position,
                                        score: candidate.score,
                                        reason: match candidate.reason.tag.as_str() {
                                            "concave" => slicer_ir::SeamReason::Concave,
                                            "sharp" => slicer_ir::SeamReason::Sharp,
                                            "user_forced" => slicer_ir::SeamReason::UserForced,
                                            _ => slicer_ir::SeamReason::Aligned,
                                        },
                                    })
                                    .collect(),
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?,
                    ..Default::default()
                },
            )))
        }
        "PrePass::SupportGeometry" => {
            let Some(output) = response.support_geometry.as_ref() else {
                return Err(
                    "native prepass response missing support-geometry output for stage PrePass::SupportGeometry"
                        .to_string(),
                );
            };
            Ok(slicer_core::PrepassStageOutput::SupportPlan(Arc::new(
                slicer_ir::SupportPlanIR {
                    entries: output
                        .entries()
                        .iter()
                        .map(|entry| -> Result<_, String> {
                            if let Some(skeleton) = entry.skeleton.as_ref() {
                                skeleton.validate().map_err(|e| {
                                    format!("native support-generation-output: skeleton {e}")
                                })?;
                            }
                            Ok(slicer_ir::SupportPlanEntry {
                                global_layer_index: entry.global_layer_index,
                                object_id: entry.object_id.clone(),
                                region_id: entry.region_id.parse().map_err(|e| {
                                    format!("invalid support region id '{}': {e}", entry.region_id)
                                })?,
                                family_id: entry.family_id.clone(),
                                demand_ids: entry.demand_ids.clone(),
                                body_ids: entry.body_ids.clone(),
                                anchor_layer_index: entry.anchor_layer_index,
                                anchor_z: entry.anchor_z,
                                roles: native_support_plan_roles(&entry.roles),
                                skeleton: entry.skeleton.clone(),
                                capabilities: entry.capabilities.clone(),
                                provenance: entry.provenance.clone(),
                                decline_reason: entry.decline_reason,
                                // SDK entry carries the full plan source chain;
                                // copy it into the committed IR without sorting.
                                variant_chain: entry.variant_chain.clone(),
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?,
                    raft_plan: output.raft_plan().cloned().map(|plan| slicer_ir::RaftPlan {
                        raft_layers: plan.raft_layers,
                        raft_first_layer_density: plan.raft_first_layer_density,
                        base_raft_layers: plan.base_raft_layers,
                        interface_raft_layers: plan.interface_raft_layers,
                    }),
                    ..Default::default()
                },
            )))
        }
        "PrePass::MeshAnalysis" => {
            let Some(output) = response.mesh_analysis.as_ref() else {
                return Err(
                    "native prepass response missing mesh-analysis output for stage PrePass::MeshAnalysis"
                        .to_string(),
                );
            };
            Ok(slicer_core::PrepassStageOutput::MeshAnalysisAuxiliary(
                Arc::new(slicer_core::MeshAnalysisAuxiliary {
                    facet_annotations: output
                        .facet_annotations()
                        .iter()
                        .map(|(id, annotation)| {
                            (
                                id.clone(),
                                slicer_core::FacetAnnotationRecord {
                                    facet_index: annotation.facet_index,
                                    slope_angle_deg: annotation.slope_angle_deg,
                                    classification: match annotation.classification {
                                        slicer_sdk::prepass_types::FacetClass::Normal => {
                                            slicer_core::FacetClassRecord::Normal
                                        }
                                        slicer_sdk::prepass_types::FacetClass::NearHorizontal => {
                                            slicer_core::FacetClassRecord::NearHorizontal
                                        }
                                        slicer_sdk::prepass_types::FacetClass::Overhang => {
                                            slicer_core::FacetClassRecord::Overhang
                                        }
                                        slicer_sdk::prepass_types::FacetClass::Bridge => {
                                            slicer_core::FacetClassRecord::Bridge
                                        }
                                        slicer_sdk::prepass_types::FacetClass::TopSurface => {
                                            slicer_core::FacetClassRecord::TopSurface
                                        }
                                        slicer_sdk::prepass_types::FacetClass::BottomSurface => {
                                            slicer_core::FacetClassRecord::BottomSurface
                                        }
                                    },
                                },
                            )
                        })
                        .collect(),
                    surface_groups: output
                        .surface_groups()
                        .iter()
                        .map(|(id, group)| {
                            (
                                id.clone(),
                                slicer_core::SurfaceGroupRecord {
                                    facet_indices: group.facet_indices.clone(),
                                    z_min: group.z_min,
                                    z_max: group.z_max,
                                    shell_count: group.shell_count,
                                },
                            )
                        })
                        .collect(),
                }),
            ))
        }
        "PrePass::SliceTransform" | "PrePass::SlicePostProcess" => {
            let Some(output) = response.slice_postprocess.as_ref() else {
                return Err(format!(
                    "native prepass response missing slice-postprocess output for stage {stage_export}"
                ));
            };
            Ok(slicer_core::PrepassStageOutput::SlicePostProcess {
                polygon_updates: output.polygon_updates().to_vec(),
                uncompensated_updates: output.uncompensated_updates().to_vec(),
                path_z_updates: output
                    .path_z_updates()
                    .iter()
                    .map(|update| slicer_core::SlicePathZUpdate {
                        key: update.key.clone(),
                        path_index: update.path_index,
                        vertex_index: update.vertex_index,
                        z: update.z,
                    })
                    .collect(),
            })
        }
        "PrePass::PaintSegmentation" => Ok(slicer_core::PrepassStageOutput::None),
        _ => Err(format!(
            "native prepass response has no output commit for stage {stage_export}"
        )),
    }
}

/// Build a native postpass request from the stage payload.
pub fn build_native_postpass_request(
    stage_export: &'static str,
    input: &PostpassStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    payload: NativePostpassInput,
) -> NativePostpassRequest {
    let _ = input;
    NativePostpassRequest {
        input: payload,
        config: (*module.config_view).clone(),
        stage_export,
    }
}

/// Commit native postpass output; text bypasses the gcode accumulator just like WASM.
pub fn commit_native_postpass_response(
    response: NativePostpassResponse,
    commands: Option<&mut Vec<slicer_ir::GCodeCommand>>,
) -> Result<slicer_ir::PostpassOutput, String> {
    match response {
        NativePostpassResponse::Text(text) => Ok(slicer_ir::PostpassOutput::TextSuccess { text }),
        NativePostpassResponse::Gcode(output_commands) => {
            let collected = output_commands
                .into_iter()
                .map(|command| Ok::<_, String>(match command {
                    GcodeOutputCommand::Command(command) => match command {
                        slicer_ir::GCodeCommand::Move {
                            x,
                            y,
                            z,
                            e,
                            f,
                            role,
                        } => GcodeCommandCollected::Move(crate::host::GcodeMoveCmd {
                            x,
                            y,
                            z,
                            e,
                            f,
                            role: ir_to_wit_extrusion_role(&role),
                        }),
                        slicer_ir::GCodeCommand::Retract {
                            length,
                            speed,
                            mode,
                        } => GcodeCommandCollected::Retract {
                            length,
                            speed,
                            mode,
                        },
                        slicer_ir::GCodeCommand::Unretract {
                            length,
                            speed,
                            mode,
                        } => GcodeCommandCollected::Unretract {
                            length,
                            speed,
                            mode,
                        },
                        slicer_ir::GCodeCommand::FanSpeed { value } => {
                            GcodeCommandCollected::FanSpeed(value)
                        }
                        slicer_ir::GCodeCommand::Temperature {
                            tool,
                            celsius,
                            wait,
                        } => GcodeCommandCollected::Temperature {
                            tool,
                            celsius,
                            wait,
                        },
                        slicer_ir::GCodeCommand::ToolChange {
                            after_entity_index,
                            from,
                            to,
                        } => GcodeCommandCollected::ToolChange {
                            after_entity_index,
                            from_tool: from,
                            to_tool: to,
                        },
                        slicer_ir::GCodeCommand::Comment { text } => {
                            GcodeCommandCollected::Comment(text)
                        }
                        slicer_ir::GCodeCommand::Raw { text } => GcodeCommandCollected::Raw(text),
                        slicer_ir::GCodeCommand::ExtrusionMode { .. } => {
                            return Err("postpass gcode output extrusion-mode has no collected-command variant".to_string());
                        }
                    },
                    GcodeOutputCommand::ZHop {
                        after_entity_index,
                        hop_height,
                    } => GcodeCommandCollected::ZHop {
                        after_entity_index,
                        hop_height,
                    },
                }))
                .collect::<Result<Vec<_>, String>>()?;
            match crate::marshal::collect_postpass_output(&collected)? {
                None => Ok(slicer_ir::PostpassOutput::GCodeSuccess),
                Some(new_commands) => {
                    if let Some(commands) = commands {
                        *commands = new_commands;
                        Ok(slicer_ir::PostpassOutput::GCodeSuccess)
                    } else {
                        Err(
                            "native gcode postpass emitted commands without a gcode accumulator"
                                .to_string(),
                        )
                    }
                }
            }
        }
    }
}

/// Build a native finalization request from completed layers.
pub fn build_native_finalization_request(
    stage_export: &'static str,
    input: &FinalizationStageInput<'_>,
    module: &CompiledModuleLive<'_>,
    layers: &[slicer_ir::LayerCollectionIR],
) -> NativeFinalizationRequest {
    let declared_keys = module.config_view.declared_keys().to_vec();
    let region_configs = match input.region_map.as_deref() {
        Some(map) => map
            .entries
            .keys()
            .map(|key| {
                (
                    key.clone(),
                    slicer_scheduler::execution_plan::project_declared_config_view(
                        map.config_for(key),
                        declared_keys.iter().map(String::as_str),
                    ),
                )
            })
            .collect(),
        None => std::collections::HashMap::new(),
    };
    NativeFinalizationRequest {
        region_configs,
        // Region keys are shown as the WASM leg shows them: `Custom` paint
        // values degrade to `ToolIndex(0)` (`finalization_region_key_ir_to_wit`).
        layers: layers
            .iter()
            .cloned()
            .map(|mut layer| {
                for entity in &mut layer.ordered_entities {
                    entity.region_key.variant_chain =
                        normalize_host_variant_chain(&entity.region_key.variant_chain);
                }
                LayerCollectionView::new(layer)
            })
            .collect(),
        config: (*module.config_view).clone(),
        stage_export,
    }
}

/// Commit finalization through the SDK builder's full merge applier.
pub fn commit_native_finalization_response(
    response: NativeFinalizationResponse,
    module: &CompiledModuleLive<'_>,
    stage_id: &str,
    layers: &mut Vec<slicer_ir::LayerCollectionIR>,
) -> Result<slicer_ir::FinalizationOutput, String> {
    if !response.output.annotations().is_empty() {
        crate::host::check_finalization_annotation_write(
            module.module_id.as_str(),
            stage_id,
            module.ir_writes,
        )?;
    }
    if !response.output.point_annotations().is_empty() {
        crate::host::check_finalization_write_path(
            module.module_id.as_str(),
            stage_id,
            module.ir_writes,
            "LayerCollectionIR.point_annotations",
        )?;
    }
    // AC-12/13: extract legacy synthetic layers before apply_to consumes the
    // builder, then drain them through the shared helper after apply_to.
    let legacy_synthetic = response.output.synthetic_layers().to_vec();
    let mut candidate = layers.clone();
    response
        .output
        .apply_to(&mut candidate)
        .map_err(|error| format!("finalization merge failed: {error}"))?;
    if !legacy_synthetic.is_empty() {
        let max_entity_id = candidate
            .iter()
            .flat_map(|l| l.ordered_entities.iter().map(|e| e.entity_id))
            .max()
            .unwrap_or(0);
        crate::finalization_drain::append_legacy_synthetic_layers(
            &mut candidate,
            &legacy_synthetic,
            max_entity_id,
        )
        .map_err(|error| format!("finalization merge failed: {error}"))?;
    }
    *layers = candidate;
    Ok(slicer_ir::FinalizationOutput::Success)
}

fn collect_infill(builder: &InfillOutputBuilder) -> InfillOutputCollected {
    InfillOutputCollected {
        sparse_paths: builder
            .sparse_paths()
            .iter()
            .map(ir_to_wit_extrusion_path)
            .collect(),
        solid_paths: builder
            .solid_paths()
            .iter()
            .map(ir_to_wit_extrusion_path)
            .collect(),
        ironing_paths: builder
            .ironing_paths()
            .iter()
            .map(ir_to_wit_extrusion_path)
            .collect(),
        sparse_path_origins: builder.sparse_path_origins().iter().map(origin).collect(),
        solid_path_origins: builder.solid_path_origins().iter().map(origin).collect(),
        ironing_path_origins: builder.ironing_path_origins().iter().map(origin).collect(),
        raft_fill: builder
            .raft_fill()
            .iter()
            .map(|polygons| ir_to_wit_expolygons(polygons))
            .collect(),
        raft_fill_origins: builder.raft_fill_origins().iter().map(origin).collect(),
        narrow_internal_solid_fill: builder
            .narrow_internal_solid_fill()
            .iter()
            .map(|polygons| ir_to_wit_expolygons(polygons))
            .collect(),
        narrow_internal_solid_fill_origins: builder
            .narrow_internal_solid_fill_origins()
            .iter()
            .map(origin)
            .collect(),
    }
}

fn collect_perimeter(builder: &PerimeterOutputBuilder) -> PerimeterOutputCollected {
    PerimeterOutputCollected {
        wall_loops: builder
            .wall_loops()
            .iter()
            .map(ir_to_wit_wall_loop)
            .collect(),
        rotated_wall_loops: builder
            .rotated_wall_loops()
            .iter()
            .map(|(_, _, wall)| ir_to_wit_wall_loop(wall))
            .collect(),
        rotated_wall_loop_origins: builder
            .rotated_wall_loop_origins()
            .iter()
            .map(origin)
            .collect(),
        wall_loop_origins: builder.wall_loop_origins().iter().map(origin).collect(),
        infill_areas: builder
            .infill_areas()
            .iter()
            .map(|areas| ir_to_wit_expolygons(areas))
            .collect(),
        infill_areas_origins: builder.infill_areas_origins().iter().map(origin).collect(),
        seam_candidates: builder
            .seam_candidates()
            .iter()
            .map(|(point, score)| {
                (
                    crate::host::Point3 {
                        x: point.x,
                        y: point.y,
                        z: point.z,
                    },
                    *score,
                )
            })
            .collect(),
        seam_candidate_origins: builder
            .seam_candidate_origins()
            .iter()
            .map(origin)
            .collect(),
        resolved_seam: builder.resolved_seam().map(|seam| {
            (
                crate::host::Point3 {
                    x: seam.point.x,
                    y: seam.point.y,
                    z: seam.point.z,
                },
                seam.wall_index,
            )
        }),
        resolved_seam_origin: builder.resolved_seam_origin().map(|origin| OriginId {
            object_id: origin.object_id.clone(),
            region_id: origin.region_id,
            variant_chain: origin.variant_chain.clone(),
        }),
    }
}

fn collect_support(builder: &SupportOutputBuilder) -> SupportOutputCollected {
    SupportOutputCollected {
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
    }
}

/// Commit a native layer response through the existing output converters.
///
/// `support_plan` is the committed `SupportPlanIR` for this slice, threaded in
/// from `dispatch_layer_call`'s `input.support_plan`. It exists so the native
/// path consumes the **same** plan the wasm path does: `deconstruct_layer_ctx`
/// forwards it to `convert_support_output_with_plan`, and until packet 224 the
/// native branch passed `None` there, silently discarding plan-derived
/// identity (family_id / body_id / demand_ids / object_id) on every
/// native-dispatched support stage.
pub fn commit_native_layer_response(
    response: &NativeLayerResponse,
    stage_export: &str,
    layer_index: u32,
    support_plan: Option<&slicer_ir::SupportPlanIR>,
) -> Result<Option<slicer_ir::LayerStageCommit>, String> {
    commit_native_layer_response_with_authored(
        response,
        stage_export,
        layer_index,
        support_plan,
        None,
        None,
    )
}

/// Commit with explicit call-local authored-coloring authority. The direct
/// transport wrapper supplies no context and remains deny-by-default.
///
/// `untagged_fallback` is the origin the wasm leg would give an untagged push
/// made before any explicit origin ([`native_untagged_origin_fallback`]).
/// The dispatcher derives it from the request it just ran; the direct wrapper
/// has no request and passes `None`, which leaves untagged pushes in the
/// synthetic bucket exactly as a wasm call with no region views would.
pub fn commit_native_layer_response_with_authored(
    response: &NativeLayerResponse,
    stage_export: &str,
    layer_index: u32,
    support_plan: Option<&SupportPlanIR>,
    authored: Option<&AuthoredColoringContext>,
    untagged_fallback: Option<OriginId>,
) -> Result<Option<slicer_ir::LayerStageCommit>, String> {
    use slicer_ir::LayerStageCommit;
    match stage_export {
        "Layer::Infill" | "Layer::InfillPostProcess" => {
            let Some(builder) = response.infill.as_ref() else {
                return Ok(None);
            };
            let mut collected = collect_infill(builder);
            resolve_infill_origins(&mut collected, untagged_fallback);
            // Keep this predicate identical to the wasm leg's (`raft_fill` and
            // `narrow_internal_solid_fill` included): a raft-only or
            // narrow-polygon-only output is NOT the empty case, so it must fall
            // through and commit its buckets rather than be collapsed into the
            // empty replacement set (ADR-0028 Amendment 2026-09-29's
            // raft-fill lesson; packet 64 adds the polygon bucket).
            if collected.sparse_paths.is_empty()
                && collected.solid_paths.is_empty()
                && collected.ironing_paths.is_empty()
                && collected.raft_fill.is_empty()
                && collected.narrow_internal_solid_fill.is_empty()
            {
                if stage_export.ends_with("PostProcess") {
                    // Native mirror of the wasm leg's empty-replacement rule:
                    // `Layer::InfillPostProcess` is replace-with-complete-
                    // re-emit (ADR-0028 §Amendment Change 3), so a ran
                    // invocation that produced zero paths has committed the
                    // empty replacement set, not "no commit". The absent-builder
                    // arm above stays `Ok(None)`: the macro's
                    // `run_infill_postprocess` shim always populates `infill`,
                    // so a missing builder is a mis-bound entry, not a ran-and-
                    // emitted-nothing linker.
                    return Ok(Some(LayerStageCommit::InfillPostProcess(
                        crate::marshal::empty_infill_replacement(layer_index),
                    )));
                }
                return Ok(None);
            }
            let ir = convert_infill_output(&collected, layer_index, authored)?;
            Ok(Some(if stage_export.ends_with("PostProcess") {
                LayerStageCommit::InfillPostProcess(ir)
            } else {
                LayerStageCommit::Infill(ir)
            }))
        }
        "Layer::Support" => {
            let Some(support) = response.support.as_ref() else {
                return Ok(None);
            };
            let mut collected = collect_support(&support.output);
            resolve_support_origins(&mut collected, untagged_fallback);
            let anchored_events = if let Some(collection) = support.collection.anchored_proposal() {
                for entity in &collection.events {
                    crate::marshal::validate_anchored_entity_geometry(entity)?;
                }
                Some(vec![collection.clone()])
            } else {
                None
            };
            if collected.support_paths.is_empty()
                && collected.interface_paths.is_empty()
                && collected.raft_paths.is_empty()
            {
                let Some(collections) = anchored_events else {
                    return Ok(None);
                };
                return Ok(Some(LayerStageCommit::AnchoredEvents(collections)));
            }
            let ir = convert_support_output_with_plan(&collected, layer_index, support_plan)?;
            Ok(Some(if let Some(anchored_events) = anchored_events {
                LayerStageCommit::SupportWithAnchoredEvents {
                    support: ir,
                    anchored_events,
                }
            } else {
                LayerStageCommit::Support(ir)
            }))
        }
        "Layer::SupportPostProcess" => {
            let Some(support) = response.support.as_ref() else {
                return Ok(None);
            };
            let mut collected = collect_support(&support.output);
            resolve_support_origins(&mut collected, untagged_fallback);
            let anchored_events = if let Some(collection) = support.collection.anchored_proposal() {
                for entity in &collection.events {
                    crate::marshal::validate_anchored_entity_geometry(entity)?;
                }
                Some(vec![collection.clone()])
            } else {
                None
            };
            if collected.support_paths.is_empty()
                && collected.interface_paths.is_empty()
                && collected.raft_paths.is_empty()
            {
                let Some(collections) = anchored_events else {
                    return Ok(None);
                };
                return Ok(Some(LayerStageCommit::AnchoredEvents(collections)));
            }
            let ir = convert_support_output_with_plan(&collected, layer_index, support_plan)?;
            Ok(Some(if let Some(anchored_events) = anchored_events {
                LayerStageCommit::SupportPostProcessWithAnchoredEvents {
                    support: ir,
                    anchored_events,
                }
            } else {
                LayerStageCommit::SupportPostProcess(ir)
            }))
        }
        "Layer::AnchoredEvents" => {
            let Some(builder) = response.anchored_events.as_ref() else {
                return Ok(None);
            };
            let Some(collection) = builder.anchored_proposal() else {
                return Ok(None);
            };
            for entity in &collection.events {
                crate::marshal::validate_anchored_entity_geometry(entity)?;
            }
            Ok(Some(LayerStageCommit::AnchoredEvents(vec![
                collection.clone()
            ])))
        }
        "Layer::Perimeters" | "Layer::PerimetersPostProcess" => {
            let Some(builder) = response.perimeters.as_ref() else {
                return Ok(None);
            };
            let mut collected = collect_perimeter(builder);
            resolve_perimeter_origins(&mut collected, untagged_fallback);
            let any = !collected.wall_loops.is_empty()
                || !collected.rotated_wall_loops.is_empty()
                || !collected.infill_areas.is_empty()
                || !collected.seam_candidates.is_empty();
            let ir = if any {
                Some(convert_perimeter_output(&collected, layer_index)?)
            } else {
                None
            };
            if stage_export.ends_with("PostProcess") {
                Ok(Some(LayerStageCommit::PerimetersPostProcess(ir)))
            } else {
                Ok(ir.map(|value| LayerStageCommit::Perimeters(value)))
            }
        }
        "Layer::PathOptimization" => {
            let Some(path) = response.path_optimization.as_ref() else {
                return Ok(None);
            };
            let mut commit = slicer_ir::PathOptimizationCommit::default();
            for (i, command) in path.output.commands().iter().enumerate() {
                match command {
                    GcodeOutputCommand::Command(command) => match command {
                        slicer_ir::GCodeCommand::ToolChange { after_entity_index, from, to } => {
                            commit.tool_changes.push(slicer_ir::ToolChange {
                                after_entity_index: *after_entity_index,
                                from_tool: *from,
                                to_tool: *to,
                            });
                        }
                        slicer_ir::GCodeCommand::Comment { text } => commit.annotations.push(
                            slicer_ir::LayerAnnotationKind::Comment(text.clone()),
                        ),
                        slicer_ir::GCodeCommand::Raw { text } => commit
                            .annotations
                            .push(slicer_ir::LayerAnnotationKind::Raw(text.clone())),
                        slicer_ir::GCodeCommand::Move { x, y, z, f, .. } => {
                            commit.travel_moves.push(slicer_ir::TravelMoveDest {
                                x: *x, y: *y, z: *z, f: *f,
                            });
                        }
                        slicer_ir::GCodeCommand::Retract { length, speed, mode } => {
                            commit.retracts.push(slicer_ir::RetractSpec {
                                length: *length, speed: *speed, is_unretract: false, mode: *mode,
                            });
                        }
                        slicer_ir::GCodeCommand::Unretract { length, speed, mode } => {
                            commit.retracts.push(slicer_ir::RetractSpec {
                                length: *length, speed: *speed, is_unretract: true, mode: *mode,
                            });
                        }
                        slicer_ir::GCodeCommand::FanSpeed { .. } => return Err(format!(
                            "native Layer::PathOptimization emitted unsupported GCode command FanSpeed at index {i}"
                        )),
                        slicer_ir::GCodeCommand::Temperature { .. } => return Err(format!(
                            "native Layer::PathOptimization emitted unsupported GCode command Temperature at index {i}"
                        )),
                        slicer_ir::GCodeCommand::ExtrusionMode { .. } => return Err(format!(
                            "native Layer::PathOptimization emitted unsupported GCode command ExtrusionMode at index {i}"
                        )),
                    },
                    GcodeOutputCommand::ZHop { hop_height, .. } => {
                        if !hop_height.is_finite() || *hop_height <= 0.0 {
                            return Err(format!(
                                "native Layer::PathOptimization push-z-hop at index {i} rejected: hop-height={hop_height} is not finite and strictly positive"
                            ));
                        }
                        commit.z_hops.push(*hop_height);
                    }
                }
            }
            commit.order_proposal = path.collection.proposal().map(|proposal| proposal.to_vec());
            Ok(Some(LayerStageCommit::PathOptimization(commit)))
        }
        _ => Err(format!(
            "native layer response has no output commit for stage {stage_export}"
        )),
    }
}

#[cfg(test)]
mod untagged_origin_tests {
    //! The native leg's mirror of the wasm drain's untagged-origin rules.
    //! Expected origins are written out literally from the wasm-side rules
    //! (`__slicer_drain_*` in `slicer-macros`, `effective_perimeter_origin` in
    //! `crates/slicer-wasm-host/src/host.rs`), not recomputed by the helpers.
    use super::*;

    fn o(object_id: &str, region_id: u64) -> OriginId {
        OriginId {
            object_id: object_id.to_string(),
            region_id,
            variant_chain: Vec::new(),
        }
    }

    fn slice_view(object_id: &str, region_id: u64) -> SliceRegionView {
        let mut view = SliceRegionView::default();
        view.set_object_id(object_id);
        view.set_region_id(region_id);
        view
    }

    fn perimeter_view(object_id: &str, region_id: u64) -> PerimeterRegionView {
        let mut view = PerimeterRegionView::default();
        view.set_object_id(object_id);
        view.set_region_id(region_id);
        view
    }

    fn request(stage_export: &'static str) -> NativeLayerRequest {
        // exhaustive: every request slot is named so the stage-to-view mapping is explicit
        NativeLayerRequest {
            layer_index: 0,
            regions: vec![slice_view("obj", 1), slice_view("obj", 2)],
            perimeter_regions: Some(vec![perimeter_view("obj", 7), perimeter_view("obj", 8)]),
            paint: None,
            prior_infill: None,
            prior_support: None,
            config: slicer_ir::ConfigView::default(),
            stage_export,
            ordered_entities: Vec::new(),
        }
    }

    #[test]
    fn fallback_is_the_last_view_of_the_list_the_stage_world_adapts() {
        for stage in [
            "Layer::Perimeters",
            "Layer::Infill",
            "Layer::Support",
            "Layer::SupportPostProcess",
            "Layer::AnchoredEvents",
        ] {
            assert_eq!(
                native_untagged_origin_fallback(&request(stage)),
                Some(o("obj", 2)),
                "{stage} adapts SliceRegionViews"
            );
        }
        for stage in [
            "Layer::PerimetersPostProcess",
            "Layer::InfillPostProcess",
            "Layer::PathOptimization",
        ] {
            assert_eq!(
                native_untagged_origin_fallback(&request(stage)),
                Some(o("obj", 8)),
                "{stage} adapts PerimeterRegionViews"
            );
        }
        let mut empty = request("Layer::Infill");
        empty.regions.clear();
        assert_eq!(native_untagged_origin_fallback(&empty), None);
    }

    #[test]
    fn untagged_infill_push_inherits_the_last_explicit_origin_in_drain_order() {
        // SDK push order: solid (untagged) then sparse (tagged). The wasm drain
        // replays sparse BEFORE solid, so the untagged solid path inherits the
        // sparse path's explicit origin, not the view fallback.
        let mut collected = InfillOutputCollected {
            sparse_path_origins: vec![Some(o("obj", 5))],
            solid_path_origins: vec![None],
            ironing_path_origins: vec![Some(o("obj", 6)), None],
            raft_fill_origins: vec![None],
            ..Default::default()
        };
        resolve_infill_origins(&mut collected, Some(o("obj", 9)));
        assert_eq!(collected.sparse_path_origins, vec![Some(o("obj", 5))]);
        assert_eq!(collected.solid_path_origins, vec![Some(o("obj", 5))]);
        assert_eq!(
            collected.ironing_path_origins,
            vec![Some(o("obj", 6)), Some(o("obj", 6))]
        );
        assert_eq!(collected.raft_fill_origins, vec![Some(o("obj", 6))]);
    }

    #[test]
    fn untagged_push_before_any_explicit_origin_takes_the_fallback() {
        let mut collected = InfillOutputCollected {
            sparse_path_origins: vec![None, Some(o("obj", 5)), None],
            ..Default::default()
        };
        resolve_infill_origins(&mut collected, Some(o("obj", 9)));
        assert_eq!(
            collected.sparse_path_origins,
            vec![Some(o("obj", 9)), Some(o("obj", 5)), Some(o("obj", 5))]
        );

        let mut no_views = InfillOutputCollected {
            sparse_path_origins: vec![None],
            ..Default::default()
        };
        resolve_infill_origins(&mut no_views, None);
        assert_eq!(no_views.sparse_path_origins, vec![None]);
    }

    #[test]
    fn perimeter_drain_skips_empty_infill_areas_and_orders_categories() {
        let area = ir_to_wit_expolygons(&[slicer_ir::ExPolygon::default()]);
        let mut collected = PerimeterOutputCollected {
            wall_loop_origins: vec![None],
            // An empty call is not drained: its tag is neither read nor set.
            infill_areas: vec![Vec::new(), area.clone(), area],
            infill_areas_origins: vec![Some(o("obj", 3)), None, Some(o("obj", 4))],
            seam_candidate_origins: vec![None],
            rotated_wall_loop_origins: vec![None],
            resolved_seam: Some((
                crate::host::Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                0,
            )),
            resolved_seam_origin: None,
            ..Default::default()
        };
        resolve_perimeter_origins(&mut collected, Some(o("obj", 9)));
        assert_eq!(collected.wall_loop_origins, vec![Some(o("obj", 9))]);
        assert_eq!(
            collected.infill_areas_origins,
            vec![Some(o("obj", 3)), Some(o("obj", 9)), Some(o("obj", 4))]
        );
        assert_eq!(collected.seam_candidate_origins, vec![Some(o("obj", 4))]);
        assert_eq!(collected.rotated_wall_loop_origins, vec![Some(o("obj", 4))]);
        assert_eq!(collected.resolved_seam_origin, Some(o("obj", 4)));
    }

    #[test]
    fn support_drain_orders_support_then_interface_then_raft() {
        let mut collected = SupportOutputCollected {
            support_path_origins: vec![None],
            interface_path_origins: vec![Some(o("obj", 2))],
            raft_path_origins: vec![None],
            ..Default::default()
        };
        resolve_support_origins(&mut collected, Some(o("obj", 9)));
        assert_eq!(collected.support_path_origins, vec![Some(o("obj", 9))]);
        assert_eq!(collected.raft_path_origins, vec![Some(o("obj", 2))]);
    }
}
