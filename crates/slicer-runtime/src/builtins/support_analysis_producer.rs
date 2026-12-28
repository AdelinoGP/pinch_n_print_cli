//! Host-owned, strategy-neutral support analysis.

use std::collections::BTreeMap;
use std::sync::Arc;

use rayon::prelude::*;
use slicer_core::algos::overhang_annotation::{
    detect_support_contacts_with_annotations, SupportContactParams,
};
use slicer_core::algos::paint_segmentation::modifier_volumes::slice_modifier_volumes;
use slicer_core::polygon_ops::{difference_ex, intersection_ex, offset, union_ex, OffsetJoinType};
use slicer_ir::mm_to_units;
use slicer_ir::resolved_config::{resolve_support_line_width_mm, ResolvedFloatOrPercent};
use slicer_ir::slice_ir::{
    ExPolygon, PaintValue, Point2, Polygon, RegionKey, SupportAnalysisIR, SupportCandidate,
    SupportCandidateSource, SupportGeometryKey, SupportSourceKey, SupportType,
};
use slicer_ir::{ConfigValue, PaintSemantic, ResolvedConfig};
use slicer_scheduler::execution_plan::{
    select_support_family, SUPPORT_FAMILY_CONFIG_KEY, SUPPORT_GENERATOR_CONFIG_KEY,
};
use slicer_wasm_host::selection::region_map_key_for_sliced_region;
use slicer_wasm_host::support_territory::SUPPORT_TERRITORY_CLEARANCE_KEY;

use crate::blackboard::Blackboard;

/// Build conservative candidates without propagating support bodies.
///
/// Candidates are **support contacts**, not model cross-sections. Each is the
/// angle-thresholded overhang region produced by
/// [`detect_support_contacts`](slicer_core::algos::overhang_annotation::detect_support_contacts),
/// mirroring canonical `detect_overhangs` (`SupportMaterial.cpp`): a contact
/// appears once, at the overhang's own Z, and geometry with no overhang yields
/// no candidates at all.
///
/// Before packet 224 this stage emitted one candidate per non-empty region per
/// layer, carrying the full model cross-section — no overhang detection of any
/// kind. Downstream planners were left to invent their own contact detection,
/// and any planner that trusted the stream necessarily produced support at
/// every layer of the model. Do not reintroduce an unfiltered candidate stream.
pub fn commit_support_analysis_builtin(
    blackboard: &mut Blackboard,
    config: &ResolvedConfig,
) -> Result<(), crate::BlackboardError> {
    let enable_support = config.support_enabled;
    // Read the typed field directly. `support_threshold_angle` is CLI-bound, so
    // `resolve_*` routes it into this field and never into `extensions` — an
    // extensions lookup here silently ignored every configured value. The macro
    // line in `slicer_ir::resolved_config` owns the default; there is no
    // host-side fallback constant and no `support_angle` fallback (that key is
    // canonical's support *pattern rotation*, not an overhang threshold).
    let threshold_angle_deg = config.support_threshold_angle;
    let mut ir = SupportAnalysisIR::default();
    ir.shared_settings
        .insert("support_enabled".to_string(), enable_support.to_string());
    ir.shared_settings.insert(
        "support_threshold_angle_deg".to_string(),
        threshold_angle_deg.to_string(),
    );
    if enable_support {
        // Unit fixtures may not run region mapping, so preserve their deterministic
        // traditional fallback while production runs consume the committed map.
        let region_map = blackboard.region_map().cloned();
        if let (Some(slices), Some(plan)) = (blackboard.slice_ir(), blackboard.layer_plan()) {
            let mut id = 0_u64;
            let mut object_bounds: BTreeMap<String, (i64, i64, i64, i64)> = BTreeMap::new();
            let mut object_tops: BTreeMap<String, (u32, &[ExPolygon])> = BTreeMap::new();
            // Layer-major contact detection state. Canonical `detect_overhangs`
            // reads `object.layers()[layer_id - 1]->lslices` -- the union of
            // *all* regions of the layer below, at object level -- and diffs
            // each of the current layer's regions against it. So we accumulate
            // (a) the per-(object, layer) reference footprint that becomes that
            // union (`SliceIR::object_reference_footprint`: the un-compensated
            // outline on an elephant-foot-compensated layer, else the region
            // polygons; packet 60, D8) and (b) one work item per (layer,
            // object, region) borrowing its printable polygons from `slices`.
            let mut object_layer_footprints: BTreeMap<(String, u32), Vec<ExPolygon>> =
                BTreeMap::new();
            let surface_classification = blackboard.surface_classification().cloned();
            // Parallel eligibility pre-pass. `derive_needs_support` is a pure
            // per-region predicate over immutable inputs, but it costs ~49 ms
            // per region on supports-on base (the object-global overhang
            // footprint is the union of every overhang facet, re-intersected
            // against each region cross-section). Run it over the same indexed
            // rayon shape as the contact pass below; `collect()` on an indexed
            // parallel iterator preserves order, so the serial consumer reads
            // the same values in the same order. Values are identical by
            // construction: the same function, the same inputs, no shared
            // mutable state.
            let eligibility_work: Vec<&slicer_ir::SlicedRegion> = slices
                .iter()
                .flat_map(|slice| slice.regions.iter())
                .filter(|region| !region.polygons.is_empty())
                .collect();
            let needs_support_by_region: Vec<bool> = eligibility_work
                .par_iter()
                .map(|region| {
                    slicer_sdk::views::SliceRegionView::from_ir(region, 0.0, Vec::new())
                        .derive_needs_support(surface_classification.as_deref())
                })
                .collect();
            let mut needs_support_index = 0_usize;
            let mut contact_work: Vec<ContactWork<'_>> = Vec::new();
            for slice in slices.iter() {
                for region in &slice.regions {
                    if region.polygons.is_empty() {
                        continue;
                    }
                    let key = SupportGeometryKey {
                        global_support_layer_index: slice.global_layer_index,
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    };
                    ir.model_occupancy.insert(key, region.polygons.clone());
                    let bounds = object_bounds.entry(region.object_id.clone()).or_insert((
                        i64::MAX,
                        i64::MIN,
                        i64::MAX,
                        i64::MIN,
                    ));
                    for polygon in &region.polygons {
                        for point in &polygon.contour.points {
                            bounds.0 = bounds.0.min(point.x);
                            bounds.1 = bounds.1.max(point.x);
                            bounds.2 = bounds.2.min(point.y);
                            bounds.3 = bounds.3.max(point.y);
                        }
                    }
                    let top = object_tops
                        .entry(region.object_id.clone())
                        .or_insert((slice.global_layer_index, region.polygons.as_slice()));
                    if slice.global_layer_index > top.0 {
                        *top = (slice.global_layer_index, region.polygons.as_slice());
                    }
                    // Feed the layer-major detection state: the object's
                    // reference footprint on this layer (taken once per
                    // object and layer) becomes its lower-layer union, and the
                    // region itself becomes one unit of contact-detection work.
                    object_layer_footprints
                        .entry((region.object_id.clone(), slice.global_layer_index))
                        .or_insert_with(|| slice.object_reference_footprint(&region.object_id));
                    // The pre-pass visits regions in exactly this order (flat
                    // map over `slices` × `regions` with the same empty filter).
                    let needs_support = needs_support_by_region[needs_support_index];
                    needs_support_index += 1;
                    contact_work.push(ContactWork {
                        layer_index: slice.global_layer_index,
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        polygons: region.polygons.as_slice(),
                        bridge_polygons: region.bridge_areas.as_slice(),
                        needs_support,
                        variant_chain: region.variant_chain.clone(),
                        // Captured once from this actual `SlicedRegion`: the
                        // exact PREPASS config address, kept separately from
                        // the SOURCE identity the candidate records. Normalizes
                        // painted non-modifier ids once; modifiers and
                        // genuinely empty chains stay unchanged.
                        address: region_map_key_for_sliced_region(slice.global_layer_index, region),
                    });
                }
            }
            // Deterministic canonical order regardless of `SliceIR` ordering.
            // Contact work is scheduled in LPT weight order below for load
            // balance, then re-sorted by canonical index so the committed
            // candidate stream is 100 % bit-identical.
            contact_work.sort_by(|a, b| {
                (a.layer_index, &a.object_id, a.region_id).cmp(&(
                    b.layer_index,
                    &b.object_id,
                    b.region_id,
                ))
            });
            let base_params = resolve_contact_params(config, threshold_angle_deg);
            let mesh = blackboard.mesh();

            // Overlap the independent print-plane occupancy slicing (SA-1) with
            // the contact pipeline (SA-2 parallel layer union -> modifier
            // slicing -> SA-6 LPT-scheduled contacts) via `rayon::join` (SA-5).
            let (print_plane_occupancy, contacts) = rayon::join(
                || collect_print_plane_occupancy(mesh, slices),
                || {
                    // Angle-thresholded contact detection, layer-major then
                    // region-major, mirroring canonical `detect_overhangs`
                    // (`SupportMaterial.cpp`). The lower-layer set is the
                    // object's whole layer below, unioned once in parallel
                    // (SA-2), and every region of the layer above is diffed
                    // against that same union.
                    let layer_union_work: Vec<((String, u32), Vec<ExPolygon>)> =
                        object_layer_footprints.into_iter().collect();
                    let object_layer_union: BTreeMap<(String, u32), Vec<ExPolygon>> =
                        layer_union_work
                            .into_par_iter()
                            .map(|(key, footprint)| (key, union_ex(&footprint)))
                            .collect();

                    // F-19: sliced support-enforcer / support-blocker modifier volumes.
                    // `crates/slicer-core/src/algos/region_mapping.rs` deliberately
                    // excludes these two paint subtypes from region splitting, so they
                    // never appear as a `variant_chain` entry -- slicing the modifier
                    // volumes here is the only way this stage can see them.
                    let modifiers =
                        ModifierGeometry::slice(mesh, &plan.global_layers, region_map.as_deref());

                    // SA-6: LPT scheduling (descending lower + region vertex
                    // count, tie-broken by canonical index) with `with_max_len(1)`
                    // so heavy bottom layers never coalesce into one Rayon chunk.
                    let layer_union_verts: BTreeMap<(&str, u32), usize> = object_layer_union
                        .iter()
                        .map(|((obj, layer), polys)| {
                            ((obj.as_str(), *layer), expolygon_vertex_count(polys))
                        })
                        .collect();
                    let mut scheduled: Vec<(usize, usize)> = contact_work
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, work)| {
                            let lower_index = work.layer_index.checked_sub(1)?;
                            let lower_v = layer_union_verts
                                .get(&(work.object_id.as_str(), lower_index))
                                .copied()
                                .unwrap_or(0);
                            let region_v = expolygon_vertex_count(work.polygons);
                            Some((idx, lower_v.saturating_add(region_v)))
                        })
                        .collect();
                    scheduled.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

                    let mut indexed_contacts: Vec<(usize, Contact)> = scheduled
                        .into_par_iter()
                        .with_max_len(1)
                        .filter_map(|(idx, _weight)| {
                            let ContactWork {
                                layer_index,
                                object_id,
                                region_id,
                                polygons,
                                bridge_polygons,
                                needs_support,
                                variant_chain,
                                address,
                            } = &contact_work[idx];
                            // Layer 0 rests on the bed and has no layer below it.
                            let lower_index = layer_index.checked_sub(1)?;
                            let empty: Vec<ExPolygon> = Vec::new();
                            let lower = object_layer_union
                                .get(&(object_id.clone(), lower_index))
                                .unwrap_or(&empty);
                            let params = SupportContactParams {
                                // Canonical scales the offset by the *lower* layer's
                                // height.
                                lower_layer_height_mm: layer_height_mm(
                                    &plan.global_layers,
                                    lower_index,
                                ),
                                bridge_polygons: bridge_polygons.to_vec(),
                                // `layer_id` is trivially available here;
                                // `enforce_support_layers` still rides neutral from
                                // `base_params` (see `resolve_contact_params`).
                                // Clone (not move) the base: `bridge_polygons` is a
                                // non-Copy field and this `Fn` closure may run
                                // multiple times under rayon.
                                layer_id: *layer_index,
                                ..base_params.clone()
                            };
                            let enforcers = modifiers.enforcers_at(object_id, *layer_index);
                            let blockers = modifiers.blockers_at(object_id, *layer_index);
                            // F-19: the auto/manual axis is a *per-region* setting --
                            // an object's regions may carry different `support_type`
                            // values -- so it is resolved from the region's own config,
                            // never from the run config. The address was captured from
                            // the actual `SlicedRegion` above: exact `entries.get`, no
                            // smallest-chain or sibling-region fallback.
                            let region_config = region_map.as_deref().and_then(|map| {
                                map.entries
                                    .get(address)
                                    .map(|plan| map.config_for_raw(plan.config))
                            });
                            let support_type =
                                effective_support_type(region_config.unwrap_or(config));
                            // Canonical `detect_contacts` applies enforcers under every
                            // support type; only its angle-thresholded branch is
                            // auto-gated. Keep the annotation attached to the
                            // thresholded result, before the enforcer union.
                            let mut cantilever_surfaces = Vec::new();
                            let mut geometry = if support_type.is_auto() && *needs_support {
                                let annotations = detect_support_contacts_with_annotations(
                                    polygons, lower, blockers, &params,
                                );
                                cantilever_surfaces = annotations.cantilever_surfaces;
                                annotations.contacts
                            } else {
                                Vec::new()
                            };
                            if !enforcers.is_empty() {
                                if let Some(enforcer_geometry) = enforcer_contacts(
                                    polygons,
                                    lower,
                                    enforcers,
                                    blockers,
                                    params.external_perimeter_width_mm,
                                ) {
                                    geometry.extend(enforcer_geometry);
                                    geometry = union_ex(&geometry);
                                }
                            }
                            if geometry.is_empty() {
                                return None;
                            }
                            // `enforced` / `blocked` describe how the region relates to
                            // the painted modifier volumes. `blocked` is tested against
                            // the region's own cross-section, not the surviving
                            // geometry, so it stays true for a candidate whose blocked
                            // part has already been subtracted away. Guard empty slices
                            // (SA-3) to skip no-op Clipper2 intersections.
                            let enforced = !enforcers.is_empty()
                                && !intersection_ex(&geometry, enforcers).is_empty();
                            let blocked = !blockers.is_empty()
                                && !intersection_ex(polygons, blockers).is_empty();
                            Some((
                                idx,
                                Contact {
                                    layer_index: *layer_index,
                                    object_id: object_id.clone(),
                                    region_id: *region_id,
                                    variant_chain: variant_chain.clone(),
                                    address: address.clone(),
                                    geometry,
                                    cantilever_surfaces,
                                    enforced,
                                    blocked,
                                },
                            ))
                        })
                        .collect();
                    indexed_contacts.sort_unstable_by_key(|(idx, _)| *idx);
                    indexed_contacts
                        .into_iter()
                        .map(|(_, c)| c)
                        .collect::<Vec<_>>()
                },
            );
            ir.print_plane_occupancy = print_plane_occupancy;

            let mut candidate_addresses: BTreeMap<SupportSourceKey, RegionKey> = BTreeMap::new();
            for Contact {
                layer_index,
                object_id,
                region_id,
                variant_chain,
                address,
                geometry,
                cantilever_surfaces,
                enforced,
                blocked,
            } in contacts
            {
                // Contacts are emitted in deterministic (layer, object, region)
                // order, so the first entry for a source keeps the previous
                // first-candidate-layer resolution.
                candidate_addresses
                    .entry(SupportSourceKey {
                        object_id: object_id.clone(),
                        region_id,
                        variant_chain: variant_chain.clone(),
                    })
                    .or_insert(address);
                if !cantilever_surfaces.is_empty() {
                    ir.cantilever_surfaces.insert(
                        SupportGeometryKey {
                            global_support_layer_index: layer_index,
                            object_id: object_id.clone(),
                            region_id,
                            variant_chain: variant_chain.clone(),
                        },
                        cantilever_surfaces,
                    );
                }
                let z = plan
                    .global_layers
                    .get(layer_index as usize)
                    .map_or(0.0, |layer| layer.z);
                ir.candidates.push(SupportCandidate {
                    id,
                    geometry,
                    source: SupportCandidateSource {
                        object_id,
                        region_id,
                        global_layer_index: layer_index,
                        z_units: mm_to_units(z),
                        variant_chain,
                    },
                    enforced,
                    blocked,
                });
                id += 1;
            }
            ir.candidates.sort_by_key(|candidate| {
                (
                    candidate.source.global_layer_index,
                    candidate.source.object_id.clone(),
                    candidate.source.region_id,
                    candidate.id,
                )
            });
            if let Some(map) = region_map.as_deref() {
                // Publish exactly one family assignment per committed SOURCE
                // origin — including eligible origins with no support contact —
                // resolved through the exact PREPASS config address captured from
                // the actual `SlicedRegion`. `entries.get` then `config_for`; no
                // smallest-chain or sibling-region fallback.
                for slice in slices.iter() {
                    for region in &slice.regions {
                        let source_key = SupportSourceKey {
                            object_id: region.object_id.clone(),
                            region_id: region.region_id,
                            variant_chain: region.variant_chain.clone(),
                        };
                        let address = candidate_addresses
                            .get(&source_key)
                            .cloned()
                            .unwrap_or_else(|| {
                                region_map_key_for_sliced_region(slice.global_layer_index, region)
                            });
                        let Some(plan) = map.entries.get(&address) else {
                            continue;
                        };
                        let family = support_family(map.config_for_raw(plan.config));
                        ir.family_assignments.entry(source_key).or_insert(family);
                    }
                }
            } else {
                // Unit fixtures may omit RegionMapIR; retain their candidate-based
                // traditional fallback in that case.
                for candidate in &ir.candidates {
                    ir.family_assignments
                        .entry(SupportSourceKey {
                            object_id: candidate.source.object_id.clone(),
                            region_id: candidate.source.region_id,
                            variant_chain: candidate.source.variant_chain.clone(),
                        })
                        .or_insert_with(|| "traditional".to_string());
                }
            }
            // Ticket 19: publish each minted modifier sub-region's own support
            // territory so families that differ across a modifier boundary can
            // be clipped to their side instead of annihilating each other.
            ir.shared_settings.insert(
                SUPPORT_TERRITORY_CLEARANCE_KEY.to_string(),
                support_territory_clearance_mm(config).to_string(),
            );
            collect_support_territory(&mut ir, blackboard.mesh(), slices);
            // SliceIR has no facet classification, so the highest observed
            // cross-section is the narrowest truthful model-termination
            // approximation. The exact-Z service uses the same fallback.
            for (object_id, (top_layer, top_polygons)) in object_tops {
                let Some(plate) = object_bounds
                    .get(&object_id)
                    .and_then(|bounds| rectangle_from_bounds(*bounds))
                else {
                    continue;
                };
                for key in ir.model_occupancy.keys() {
                    if key.object_id == object_id && key.global_support_layer_index == top_layer {
                        ir.termination_surfaces.insert(
                            key.clone(),
                            top_polygons
                                .iter()
                                .cloned()
                                .chain(std::iter::once(plate.clone()))
                                .collect(),
                        );
                    }
                }
                ir.baseline_feasible_envelope.push(plate);
            }
        }
    }
    blackboard.commit_support_analysis(Arc::new(ir))
}

/// Fill `SupportAnalysisIR::print_plane_occupancy` with each object's model
/// cross-section at every layer's **print plane** (`layer.z`).
///
/// The host's `validate_entry` gate queries exact-Z occupancy at
/// `SupportPlanEntry::anchor_z`, which is `mm_to_units(layer.z)`; the planner's
/// `model_occupancy` carve is midpoint-sampled instead, so a body that clears
/// the midpoint can still overlap the print plane. Publishing the validated
/// plane lets the planner carve against both.
///
/// The plane is quantized through `mm_to_units` → `units_to_mm` because that is
/// the exact argument `validate_entry` passes to the query service; slicing at
/// the unquantized `layer.z` would leave a sub-unit plane difference and a
/// sliver overlap the zero-tolerance gate then rejects.
///
/// Planes are batched per object (`slice_mesh_ex` takes a plane list) and kept
/// ascending, so the cost is one mesh walk per object, not one per layer.
fn collect_print_plane_occupancy(
    mesh: &slicer_ir::MeshIR,
    slices: &[slicer_ir::SliceIR],
) -> Vec<slicer_ir::SupportAnalysisPrintPlaneEntry> {
    // (object, layer) is the identity: the exact-Z query is object-wide, so a
    // second region on the same layer must not duplicate the cross-section.
    let mut layers_by_object: BTreeMap<&str, BTreeMap<u32, f32>> = BTreeMap::new();
    for slice in slices {
        let plane_z = slicer_ir::units_to_mm(slicer_ir::mm_to_units(slice.z));
        for region in &slice.regions {
            if region.polygons.is_empty() {
                continue;
            }
            layers_by_object
                .entry(region.object_id.as_str())
                .or_default()
                .entry(slice.global_layer_index)
                .or_insert(plane_z);
        }
    }

    let mut entries = Vec::new();
    for (object_id, layers) in layers_by_object {
        let Some(object) = mesh.objects.iter().find(|object| object.id == object_id) else {
            continue;
        };
        let world_mesh = slicer_core::algos::prepass_slice::object_world_mesh(object);
        let planes: Vec<f32> = layers.values().copied().collect();
        let sections = slicer_core::slice_mesh_ex_parallel(&world_mesh, &planes);
        for ((layer_index, _), polygons) in layers.into_iter().zip(sections) {
            entries.push(slicer_ir::SupportAnalysisPrintPlaneEntry {
                global_support_layer_index: layer_index,
                object_id: object_id.to_string(),
                polygons,
            });
        }
    }
    entries
}

/// Clearance base-family bodies keep from foreign territory: the already
/// expanded support line width, so the two families never share an extrusion
/// path.
fn support_territory_clearance_mm(config: &ResolvedConfig) -> f32 {
    let nozzle_diameter_mm = match config.extensions.get("nozzle_diameter") {
        Some(ConfigValue::Float(value)) => *value as f32,
        Some(ConfigValue::Int(value)) => *value as f32,
        _ => 0.4,
    };
    resolve_support_line_width_mm(
        config.support_line_width,
        config.line_width as f32,
        nozzle_diameter_mm,
    )
}

/// Fill `SupportAnalysisIR::support_territory` with the full cross-section of
/// every parameter-modifier volume that minted a family-assigned sub-region.
///
/// The footprint is sliced per layer Z exactly as
/// `crate::region_partition::split_modifier_sub_regions_for_prepass` does, so
/// the FNV-derived id from `slicer_ir::modifier_sub_region_id` matches the
/// region map byte-for-byte. Support enforcer / blocker volumes are not
/// parameter modifiers and mint no sub-region; they are skipped with the same
/// rule as region partitioning. The footprint is deliberately NOT clipped by
/// the model: support lives in the free air under it.
fn collect_support_territory(
    ir: &mut SupportAnalysisIR,
    mesh: &slicer_ir::MeshIR,
    slices: &[slicer_ir::SliceIR],
) {
    for object in &mesh.objects {
        if object.modifier_volumes.is_empty() {
            continue;
        }
        let base_sources: Vec<(u64, Vec<(String, PaintValue)>)> = ir
            .family_assignments
            .keys()
            .filter(|key| {
                key.object_id == object.id
                    && !slicer_ir::is_modifier_namespace_id(key.region_id)
                    && slicer_ir::modifier_sub_region_id_fits(key.region_id)
            })
            .map(|key| (key.region_id, key.variant_chain.clone()))
            .collect();
        if base_sources.is_empty() {
            continue;
        }
        for modifier in &object.modifier_volumes {
            let is_support_modifier = match modifier.kind() {
                slicer_ir::ModifierKind::ParameterModifier => false,
                slicer_ir::ModifierKind::NegativePart => false,
                slicer_ir::ModifierKind::SupportEnforcer => true,
                slicer_ir::ModifierKind::SupportBlocker => true,
            };
            if is_support_modifier
                || modifier.mesh.vertices.is_empty()
                || modifier.mesh.indices.is_empty()
            {
                continue;
            }
            for slice in slices {
                let footprint = slicer_core::slice_mesh_ex(&modifier.mesh, &[slice.z])
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                if footprint.is_empty() {
                    continue;
                }
                for (base_region_id, base_chain) in &base_sources {
                    let sub_region_id =
                        slicer_ir::modifier_sub_region_id(*base_region_id, &object.id, &footprint);
                    // The child inherits its parent's exact ordered chain; the
                    // lookup is the child's full source origin, not a pair key.
                    if !ir.family_assignments.contains_key(&SupportSourceKey {
                        object_id: object.id.clone(),
                        region_id: sub_region_id,
                        variant_chain: base_chain.clone(),
                    }) {
                        continue;
                    }
                    ir.support_territory.insert(
                        SupportGeometryKey {
                            global_support_layer_index: slice.global_layer_index,
                            object_id: object.id.clone(),
                            region_id: sub_region_id,
                            variant_chain: base_chain.clone(),
                        },
                        footprint.clone(),
                    );
                }
            }
        }
    }
}

/// Canonical `SUPPORT_SURFACES_OFFSET_PARAMETERS` is `jtSquare, 0.` — every
/// offset in the support-contact pipeline uses a square join. Mirrors the
/// private constant of the same shape in
/// `slicer_core::algos::overhang_annotation`.
const SUPPORT_SURFACES_JOIN: OffsetJoinType = OffsetJoinType::Square;
/// Arc tolerance for the offsets above; irrelevant for a square join, but the
/// parameter is not optional.
const OFFSET_ARC_TOLERANCE_MM: f32 = 0.01;

/// The *enforcer* half of canonical `detect_contacts` (`SupportMaterial.cpp`):
///
/// ```text
/// enforcer_polygons = diff(intersection(layer.lslices, enforcer_polygons_src),
///                          expand(lower_layer_polygons, 0.05f * no_interface_offset));
/// ```
///
/// "Enforce supports (as if with 90 degrees of slope) for the regions covered
/// by the enforcer meshes" — so no angle threshold applies, but area that
/// already rests on the layer below is still excluded (canonical inflates the
/// lower layer "just a tiny bit to avoid intersection of the overhang areas
/// with the object"). `no_interface_offset` is canonical's minimum external
/// perimeter width, which this stage carries as
/// `SupportContactParams::external_perimeter_width_mm`.
///
/// Canonical intersects the enforcer with the whole layer (`layer.lslices`);
/// this entry point is per-region and the per-region results union to the same
/// area.
///
/// Returns `None` when nothing survives, matching the caller's
/// "no candidate for this region" contract.
fn enforcer_contacts(
    region_polygons: &[ExPolygon],
    lower_layer_polygons: &[ExPolygon],
    enforcers: &[ExPolygon],
    blockers: &[ExPolygon],
    external_perimeter_width_mm: f32,
) -> Option<Vec<ExPolygon>> {
    if enforcers.is_empty() {
        return None;
    }
    let covered = intersection_ex(region_polygons, enforcers);
    if covered.is_empty() {
        return None;
    }
    let grown_lower = offset(
        lower_layer_polygons,
        0.05 * external_perimeter_width_mm,
        SUPPORT_SURFACES_JOIN,
        OFFSET_ARC_TOLERANCE_MM,
    );
    let contacts = difference_ex(&covered, &grown_lower);
    if contacts.is_empty() {
        return None;
    }
    // Canonical applies the blockers to the whole contact set of the layer.
    let contacts = if blockers.is_empty() {
        contacts
    } else {
        difference_ex(&contacts, blockers)
    };
    (!contacts.is_empty()).then(|| union_ex(&contacts))
}

/// Total contour + hole vertex count of a polygon slice, used as the LPT
/// scheduling weight for contact work items.
fn expolygon_vertex_count(polys: &[ExPolygon]) -> usize {
    polys
        .iter()
        .map(|ep| ep.contour.points.len() + ep.holes.iter().map(|h| h.points.len()).sum::<usize>())
        .sum()
}

/// One unit of contact-detection work, captured per actual `SlicedRegion`.
///
/// Carries the SOURCE ordered chain (candidate identity) and the exact PREPASS
/// config address (derived once via `region_map_key_for_sliced_region`) side by
/// side; the two are never conflated. `address` is kept so the parallel pass
/// does not re-derive or widen it into a sibling lookup.
struct ContactWork<'a> {
    layer_index: u32,
    object_id: String,
    region_id: u64,
    polygons: &'a [ExPolygon],
    /// The region's host-derived `SlicedRegion::bridge_areas`, consumed by the
    /// `bridge_no_support` gate (P30).
    bridge_polygons: &'a [ExPolygon],
    needs_support: bool,
    variant_chain: Vec<(String, PaintValue)>,
    address: RegionKey,
}

/// One detected support contact, before it becomes a [`SupportCandidate`].
struct Contact {
    layer_index: u32,
    object_id: String,
    region_id: u64,
    variant_chain: Vec<(String, PaintValue)>,
    /// Exact PREPASS config address captured from the source region.
    address: RegionKey,
    geometry: Vec<ExPolygon>,
    cantilever_surfaces: Vec<ExPolygon>,
    enforced: bool,
    blocked: bool,
}

/// Sliced support-enforcer / support-blocker modifier volumes, keyed by
/// `(object_id, global_layer_index)`.
///
/// Painted support enforcers and blockers are carried as *modifier volumes* on
/// `ObjectMesh`, not as region variants:
/// `slicer_core::algos::region_mapping` deliberately keeps
/// `PaintSemantic::SupportEnforcer` / `SupportBlocker` out of region splitting,
/// so they never reach this stage through `RegionKey::variant_chain`. Slicing
/// the volumes with
/// [`slice_modifier_volumes`](slicer_core::algos::paint_segmentation::modifier_volumes::slice_modifier_volumes)
/// is the only source.
///
/// The slice is taken **per object** rather than over the whole `MeshIR` at
/// once, because `slice_modifier_volumes` merges every object's volumes into a
/// single per-semantic bucket and would otherwise let one object's enforcer
/// force support on another object that happens to overlap it in XY.
#[derive(Default)]
struct ModifierGeometry {
    enforcers: BTreeMap<(String, u32), Vec<ExPolygon>>,
    blockers: BTreeMap<(String, u32), Vec<ExPolygon>>,
}

impl ModifierGeometry {
    fn slice(
        mesh: &slicer_ir::MeshIR,
        global_layers: &[slicer_ir::slice_ir::GlobalLayer],
        region_map: Option<&slicer_ir::RegionMapIR>,
    ) -> Self {
        let mut geometry = ModifierGeometry::default();
        for object in &mesh.objects {
            if object.modifier_volumes.is_empty() {
                continue;
            }
            // Per-object scoping: hand the slicer exactly one object's volumes.
            let scoped = slicer_ir::MeshIR {
                schema_version: mesh.schema_version,
                objects: vec![slicer_ir::slice_ir::ObjectMesh {
                    id: object.id.clone(),
                    mesh: slicer_ir::slice_ir::IndexedTriangleSet::default(),
                    transform: object.transform,
                    config: object.config.clone(),
                    modifier_volumes: object.modifier_volumes.clone(),
                    paint_data: None,
                    world_z_extent: object.world_z_extent,
                    model_rotation_z_deg: 0.0,
                }],
                build_volume: mesh.build_volume,
            };
            // Support enforcer/blocker volumes are sampled on the same plane as
            // the object cross-section (canonical `compute_slice_z`), using the
            // widest band among this object's active regions at the layer.
            let object_zs: Vec<f32> = global_layers
                .iter()
                .map(|layer| {
                    let band = layer
                        .active_regions
                        .iter()
                        .filter(|region| region.object_id == object.id)
                        .map(|region| region.effective_layer_height)
                        .fold(0.0_f32, f32::max);
                    slicer_core::algos::prepass_slice::layer_sample_plane_z_for_object(
                        region_map,
                        layer.index,
                        &object.id,
                        layer.z,
                        band,
                    )
                    .unwrap_or_else(|_| {
                        slicer_core::algos::prepass_slice::layer_sample_plane_z(layer.z, band)
                    })
                })
                .collect();
            for (position, entries) in slice_modifier_volumes(&scoped, &object_zs)
                .into_iter()
                .enumerate()
            {
                // `layer_zs` is built from `global_layers` in order, so the
                // outer index is that slot's position; the candidate stream is
                // keyed by `GlobalLayer::index`, which is what gets stored.
                let Some(layer) = global_layers.get(position) else {
                    continue;
                };
                for entry in entries {
                    if entry.polygons.is_empty() {
                        continue;
                    }
                    let bucket = match entry.semantic {
                        PaintSemantic::SupportEnforcer => &mut geometry.enforcers,
                        PaintSemantic::SupportBlocker => &mut geometry.blockers,
                        _ => continue,
                    };
                    bucket
                        .entry((object.id.clone(), layer.index))
                        .or_default()
                        .extend(entry.polygons);
                }
            }
        }
        for polygons in geometry
            .enforcers
            .values_mut()
            .chain(geometry.blockers.values_mut())
        {
            *polygons = union_ex(polygons);
        }
        geometry
    }

    fn enforcers_at(&self, object_id: &str, layer_index: u32) -> &[ExPolygon] {
        Self::at(&self.enforcers, object_id, layer_index)
    }

    fn blockers_at(&self, object_id: &str, layer_index: u32) -> &[ExPolygon] {
        Self::at(&self.blockers, object_id, layer_index)
    }

    fn at<'a>(
        map: &'a BTreeMap<(String, u32), Vec<ExPolygon>>,
        object_id: &str,
        layer_index: u32,
    ) -> &'a [ExPolygon] {
        map.get(&(object_id.to_string(), layer_index))
            .map_or(&[][..], Vec::as_slice)
    }
}

/// The region's effective `support_type`.
///
/// The raw OrcaSlicer spelling rides in `extensions` (that is the channel a 3MF
/// sidecar's `support_type` reaches pnp through, and it is what
/// `support_family` already consults); the typed field is the fallback. An
/// unrecognised extension string falls back to the typed field rather than
/// silently forcing auto.
fn effective_support_type(config: &ResolvedConfig) -> SupportType {
    config
        .extensions
        .get(SUPPORT_GENERATOR_CONFIG_KEY)
        .and_then(|value| match value {
            ConfigValue::String(value) => SupportType::from_canonical_str(value),
            _ => None,
        })
        .unwrap_or(config.support_type)
}

/// Resolves the config half of [`SupportContactParams`] once per slice.
///
/// * `fw` -- the external-perimeter extrusion width -- is read as extensions
///   `outer_wall_line_width`, falling back to the typed `line_width` field,
///   falling back to `0.4` mm. This mirrors `resolve_line_width_mm` in
///   `crate::builtins::overhang_annotation_producer`, the resolution
///   `annotate_overhangs`' caller already uses.
/// * `support_threshold_overlap` is canonical
///   `ConfigOptionFloatOrPercent(50., true)`, i.e. 50% of `fw` by default, and
///   resolves against `fw` as its base.
/// * `support_expansion` is canonical `coFloat`, default `0`.
///
/// `lower_layer_height_mm` is per-layer and is filled in by the caller.
fn resolve_contact_params(
    config: &ResolvedConfig,
    threshold_angle_deg: f32,
) -> SupportContactParams {
    let typed_line_width = if config.line_width > 0.0 {
        config.line_width as f32
    } else {
        DEFAULT_LINE_WIDTH_MM
    };
    let external_perimeter_width_mm =
        extension_float(config, "outer_wall_line_width").unwrap_or(typed_line_width);
    let threshold_overlap_mm = extension_abs_value(
        config,
        "support_threshold_overlap",
        external_perimeter_width_mm,
    )
    .or_else(|| {
        resolved_float_or_percent_abs(
            config.support_threshold_overlap,
            external_perimeter_width_mm,
        )
    })
    .unwrap_or(DEFAULT_THRESHOLD_OVERLAP_FRACTION * external_perimeter_width_mm);
    // Canonical family/mode gating for the two contact filters. The kernel is
    // shared by both families, so the canonical conditions are resolved here at
    // the one place the region's family and auto/manual mode are both known:
    // * `support_critical_regions_only` — classic tree `detect_overhangs`
    //   reads it only when `is_auto(stype)` and the family is tree.
    // * `support_remove_small_overhang` — traditional `top_contact_layers`
    //   reads it unconditionally; classic tree `detect_overhangs` gates it on
    //   `is_auto(stype)`. Organic never reads it.
    let family = support_family(config);
    let family_is_tree = family == "tree";
    let family_is_traditional = family == "traditional";
    let is_auto = effective_support_type(config).is_auto();
    SupportContactParams {
        threshold_angle_deg,
        lower_layer_height_mm: 0.0,
        external_perimeter_width_mm,
        threshold_overlap_mm,
        xy_expansion_mm: extension_float(config, "support_expansion")
            .unwrap_or(config.support_expansion),
        // Bridge polygons are supplied per region by the caller. The typed
        // field is the canonical gate and is already emitted by
        // `ResolvedConfig::to_config_map`.
        bridge_no_support: config.bridge_no_support,
        bridge_polygons: Vec::new(),
        // Sharp-tail detection is no longer a knob: canonical froze it ON
        // (`g_config_support_sharp_tails`, `libslic3r.h`) and retired the key
        // into `PrintConfigDef::handle_legacy`'s obsolete-key `ignore` set, so
        // `detect_support_contacts` gates on its own
        // `SHARP_TAIL_OBJECT_BOTTOM_EXCEPTION` constant and there is nothing to
        // source here.
        //
        // `enforce_support_layers` IS a live config key
        // (`ResolvedConfig::enforce_support_layers`, canonical `coInt`) and is
        // the one audit survivor still severed: packet 265 (P13, ticket 20,
        // `status: draft`) specifies the read, so the window in
        // `detect_support_contacts` rides at 0 regardless of the profile.
        // `bridge_no_support` is NOT severed — the flag below is wired and the
        // commit loop supplies per-region `bridge_polygons` from
        // `SlicedRegion::bridge_areas` (P30, `e7404ff1`).
        enforce_support_layers: 0,
        critical_regions_only: config.support_critical_regions_only && family_is_tree && is_auto,
        remove_small_overhang: config.support_remove_small_overhang
            && (family_is_traditional || is_auto),
        line_width_mm: typed_line_width,
        layer_id: 0,
        // Object-bottom boundary. Without this read the raft-aware predicates
        // in `detect_support_contacts` would ride at their default and the
        // conversion would be inert.
        raft_layers: extension_u32(config, "support_raft_layers").unwrap_or(0),
    }
}

/// `extensions` read for a non-negative integer knob. Negative values clamp to
/// `0`: `support_raft_layers` is a count and canonical treats it as such.
fn extension_u32(config: &ResolvedConfig, key: &str) -> Option<u32> {
    match config.extensions.get(key)? {
        ConfigValue::Int(value) => Some((*value).max(0) as u32),
        _ => None,
    }
}

/// Line width used when neither `outer_wall_line_width` nor the typed
/// `line_width` field carries a positive value (the typed field defaults to
/// `0.0`, which would silently disable the tiny-spot filter). Matches the
/// guest-side default used by `classic-perimeters`/`arachne-perimeters`.
const DEFAULT_LINE_WIDTH_MM: f32 = 0.4;

/// Canonical `support_threshold_overlap` default: `ConfigOptionFloatOrPercent(50., true)`.
const DEFAULT_THRESHOLD_OVERLAP_FRACTION: f32 = 0.5;

fn resolved_float_or_percent_abs(value: ResolvedFloatOrPercent, base: f32) -> Option<f32> {
    if value.is_percent {
        (base > 0.0).then(|| value.value as f32 / 100.0 * base)
    } else {
        Some(value.value as f32)
    }
}

/// Absolute (non-percent) float read from `extensions`.
fn extension_float(config: &ResolvedConfig, key: &str) -> Option<f32> {
    match config.extensions.get(key)? {
        ConfigValue::Float(value) => Some(*value as f32),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => Some(*value as f32),
        _ => None,
    }
}

/// `extensions` read mirroring `ConfigOptionFloatOrPercent::get_abs_value`:
/// a percent resolves against `base`, an absolute value is returned unchanged.
fn extension_abs_value(config: &ResolvedConfig, key: &str, base: f32) -> Option<f32> {
    match config.extensions.get(key)? {
        ConfigValue::Percent(percent) => (base > 0.0).then(|| *percent as f32 / 100.0 * base),
        ConfigValue::FloatOrPercent { value, is_percent } => {
            if *is_percent {
                (base > 0.0).then(|| *value as f32 / 100.0 * base)
            } else {
                Some(*value as f32)
            }
        }
        ConfigValue::Float(value) => Some(*value as f32),
        _ => None,
    }
}

fn support_family(config: &ResolvedConfig) -> String {
    let support_family = config
        .extensions
        .get(SUPPORT_FAMILY_CONFIG_KEY)
        .and_then(|value| match value {
            ConfigValue::String(value) => Some(value.as_str()),
            _ => None,
        });
    let support_type = config
        .extensions
        .get(SUPPORT_GENERATOR_CONFIG_KEY)
        .and_then(|value| match value {
            ConfigValue::String(value) => Some(value.as_str()),
            _ => None,
        })
        .or(config.support_type.family_claim());
    select_support_family(support_family, support_type).to_string()
}

/// Effective printed height of `layer_index`, derived as the Z delta from the
/// layer below. Canonical scales the contact offset by the *lower* layer's
/// height, so this is the value the detector needs per entry. Layer 0 has no
/// predecessor and takes its own Z as its height.
fn layer_height_mm(global_layers: &[slicer_ir::slice_ir::GlobalLayer], layer_index: u32) -> f32 {
    let Some(layer) = global_layers.iter().find(|l| l.index == layer_index) else {
        return 0.0;
    };
    if layer_index == 0 {
        return layer.z;
    }
    global_layers
        .iter()
        .find(|l| l.index == layer_index - 1)
        .map_or(layer.z, |below| layer.z - below.z)
}

fn rectangle_from_bounds((min_x, max_x, min_y, max_y): (i64, i64, i64, i64)) -> Option<ExPolygon> {
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    Some(ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: min_x, y: min_y },
                Point2 { x: max_x, y: min_y },
                Point2 { x: max_x, y: max_y },
                Point2 { x: min_x, y: max_y },
            ],
        },
        holes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{
        ConfigValue, GlobalLayer, LayerPlanIR, MeshIR, RegionKey, RegionMapIR, RegionPlan,
        ResolvedConfig, SliceIR, SlicedRegion,
    };

    /// Axis-aligned square in **millimetres**.
    ///
    /// Fixtures here must be mm-scale: contact detection now runs canonical's
    /// `-0.1 * fw` tiny-spot filter, so the raw-unit squares this module used
    /// before (~30 units ~= 0.003mm) are far below one line width and are
    /// filtered away entirely. The geometry below is sized in whole
    /// millimetres for the same reason.
    fn square(x_mm: f32, y_mm: f32, size_mm: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x_mm, y_mm),
                    Point2::from_mm(x_mm + size_mm, y_mm),
                    Point2::from_mm(x_mm + size_mm, y_mm + size_mm),
                    Point2::from_mm(x_mm, y_mm + size_mm),
                ],
            },
            holes: Vec::new(),
        }
    }

    /// Two 0.2mm-thick layers at realistic Z. `GlobalLayer::default()` has
    /// `z == 0`, which makes every layer height 0 and therefore every
    /// `lower_layer_offset` 0 — a plain difference, never the angle-thresholded
    /// path these fixtures mean to exercise.
    fn global_layers(count: u32) -> Vec<GlobalLayer> {
        (0..count)
            .map(|index| GlobalLayer {
                index,
                z: (index + 1) as f32 * 0.2,
                ..GlobalLayer::default()
            })
            .collect()
    }

    fn support_enabled_config() -> ResolvedConfig {
        ResolvedConfig {
            support_enabled: true,
            ..ResolvedConfig::default()
        }
    }

    /// The raft boundary must survive the ONLY `ResolvedConfig` bridge into
    /// `SupportContactParams`. Without this read the object-bottom predicates
    /// in `detect_support_contacts` ride at their `0` default and the audit
    /// conversion is inert.
    #[test]
    fn resolve_contact_params_sources_support_filters() {
        let config_with_support_type = |support_type: &str| ResolvedConfig {
            support_critical_regions_only: true,
            support_remove_small_overhang: true,
            line_width: 0.45,
            extensions: [(
                SUPPORT_GENERATOR_CONFIG_KEY.to_string(),
                ConfigValue::String(support_type.to_string()),
            )]
            .into_iter()
            .collect(),
            ..ResolvedConfig::default()
        };

        // Traditional family: `support_critical_regions_only` is tree-auto
        // only, so it must stay false here even when configured true.
        let traditional = resolve_contact_params(&config_with_support_type("normal(auto)"), 30.0);
        assert!(!traditional.critical_regions_only);
        assert!(traditional.remove_small_overhang);
        assert_eq!(traditional.line_width_mm, 0.45);

        // Tree auto: both canonical gates are open.
        let tree_auto = resolve_contact_params(&config_with_support_type("tree(auto)"), 30.0);
        assert!(tree_auto.critical_regions_only);
        assert!(tree_auto.remove_small_overhang);

        // Tree manual: neither the critical filter nor the traditional
        // small-overhang filter runs.
        let tree_manual = resolve_contact_params(&config_with_support_type("tree(manual)"), 30.0);
        assert!(!tree_manual.critical_regions_only);
        assert!(!tree_manual.remove_small_overhang);

        // Traditional with the key disabled stays disabled.
        let traditional_off = ResolvedConfig {
            support_remove_small_overhang: false,
            ..ResolvedConfig::default()
        };
        let params = resolve_contact_params(&traditional_off, 30.0);
        assert!(!params.critical_regions_only);
        assert!(!params.remove_small_overhang);

        // AC-N1: `enforce_support_layers` remains severed at 0 regardless of
        // the configured typed field (ticket 221's X9 item).
        let severed = ResolvedConfig {
            enforce_support_layers: 4,
            ..ResolvedConfig::default()
        };
        assert_eq!(
            resolve_contact_params(&severed, 30.0).enforce_support_layers,
            0
        );
    }

    #[test]
    fn resolve_contact_params_carries_raft_boundary_from_config() {
        let mut with_raft = ResolvedConfig::default();
        with_raft
            .extensions
            .insert("support_raft_layers".to_string(), ConfigValue::Int(2));
        assert_eq!(resolve_contact_params(&with_raft, 30.0).raft_layers, 2);

        // No raft configured: the boundary is layer 0, i.e. pre-raft behaviour.
        assert_eq!(
            resolve_contact_params(&ResolvedConfig::default(), 30.0).raft_layers,
            0
        );
    }

    #[test]
    fn resolve_contact_params_uses_typed_threshold_overlap_percent_and_literal() {
        let percent = ResolvedConfig {
            support_threshold_overlap: ResolvedFloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
            ..ResolvedConfig::default()
        };
        assert_eq!(
            resolve_contact_params(&percent, 30.0).threshold_overlap_mm,
            0.2
        );

        let literal = ResolvedConfig {
            support_threshold_overlap: ResolvedFloatOrPercent {
                value: 0.12,
                is_percent: false,
            },
            ..ResolvedConfig::default()
        };
        assert_eq!(
            resolve_contact_params(&literal, 30.0).threshold_overlap_mm,
            0.12
        );
    }

    /// Commits a two-layer, single-region slice stack for object `"object"`,
    /// region 3, with the given lower and upper footprints.
    fn blackboard_with_stack(lower: &ExPolygon, upper: &ExPolygon) -> Blackboard {
        blackboard_with_stack_and_mesh(lower, upper, MeshIR::default())
    }

    /// As [`blackboard_with_stack`], but seeds the upper region with the
    /// host-derived bridge polygons consumed by support analysis.
    fn blackboard_with_stack_and_bridge(
        lower: &ExPolygon,
        upper: &ExPolygon,
        bridge_polygons: Vec<ExPolygon>,
    ) -> Blackboard {
        let mut blackboard = blackboard_with_stack(lower, upper);
        let mut slices = blackboard.slice_ir().unwrap().as_ref().clone();
        slices[1].regions[0].bridge_areas = bridge_polygons;
        blackboard.replace_slice_ir(Arc::new(slices)).unwrap();
        blackboard
    }

    /// As [`blackboard_with_stack`], but with a caller-supplied `MeshIR` so a
    /// fixture can carry support-enforcer / support-blocker modifier volumes.
    fn blackboard_with_stack_and_mesh(
        lower: &ExPolygon,
        upper: &ExPolygon,
        mesh: MeshIR,
    ) -> Blackboard {
        let mut blackboard = Blackboard::new(Arc::new(mesh), 2);
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: global_layers(2),
                ..LayerPlanIR::default()
            }))
            .unwrap();
        blackboard
            .commit_slice_ir(Arc::new(vec![
                SliceIR {
                    global_layer_index: 0,
                    regions: vec![SlicedRegion {
                        object_id: "object".to_string(),
                        region_id: 3,
                        polygons: vec![lower.clone()],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 1,
                    regions: vec![SlicedRegion {
                        object_id: "object".to_string(),
                        region_id: 3,
                        polygons: vec![upper.clone()],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
            ]))
            .unwrap();
        blackboard
    }

    #[test]
    fn support_analysis_populates_all_derivable_inputs() {
        // Layer 1 is a 5mm square overhanging a 3mm one by 1mm on every side,
        // so layer 1 genuinely overhangs at the default 30-degree threshold
        // (0.2mm layer / tan(31 deg) = 0.33mm of required overlap).
        let lower = square(1.0, 2.0, 3.0);
        let upper = square(0.0, 1.0, 5.0);
        let mut blackboard = blackboard_with_stack(&lower, &upper);

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let analysis = blackboard.support_analysis().unwrap();
        let key = SupportGeometryKey {
            global_support_layer_index: 0,
            object_id: "object".to_string(),
            region_id: 3,
            variant_chain: Vec::new(),
        };
        assert_eq!(
            analysis.shared_settings.get("support_enabled"),
            Some(&"true".to_string())
        );
        assert_eq!(
            analysis.model_occupancy.get(&key),
            Some(&vec![lower.clone()])
        );

        // Candidates are support contacts, not cross-sections: exactly one, at
        // the overhanging layer, and never at the supported layer below it.
        assert_eq!(analysis.candidates.len(), 1);
        assert_eq!(analysis.candidates[0].source.global_layer_index, 1);
        assert_eq!(analysis.candidates[0].source.object_id, "object");
        assert_eq!(analysis.candidates[0].source.region_id, 3);
        assert!(!analysis.candidates[0].enforced);
        assert!(!analysis.candidates[0].blocked);
        // The contact is the overhanging remainder, strictly smaller than the
        // upper cross-section it came from.
        assert!(!analysis.candidates[0].geometry.is_empty());
        assert_ne!(analysis.candidates[0].geometry, vec![upper.clone()]);

        let termination_key = SupportGeometryKey {
            global_support_layer_index: 1,
            object_id: "object".to_string(),
            region_id: 3,
            variant_chain: Vec::new(),
        };
        assert_eq!(analysis.termination_surfaces.len(), 1);
        assert_eq!(analysis.termination_surfaces[&termination_key].len(), 2);
        assert_eq!(analysis.termination_surfaces[&termination_key][0], upper);
        assert!(!analysis.termination_surfaces.contains_key(&key));
        assert_eq!(analysis.baseline_feasible_envelope.len(), 1);
        assert_eq!(
            analysis.baseline_feasible_envelope[0].contour.points.len(),
            4
        );
        assert_eq!(
            analysis.family_assignments.get(&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: 3,
                variant_chain: Vec::new(),
            }),
            Some(&"traditional".to_string())
        );
    }

    #[test]
    fn region_covered_by_the_layer_above_is_not_a_candidate() {
        // A region fully covered from above is not an overhang, so no contact
        // may be emitted for it. This rule lives here, not in a planner: the
        // planners receive finished contacts and own routing, not the judgement
        // of what counts as an overhang.
        //
        // Inherited from the traditional planner's former
        // `fully_covered_candidate_is_declined`, which asserted this shape but
        // actually passed on an unrelated empty-mesh path.
        let wide = square(0.0, 0.0, 4.0);
        let narrow = square(1.0, 1.0, 1.0);
        // Layer 0 is wide, layer 1 is narrow and sits entirely within it.
        let mut blackboard = blackboard_with_stack(&wide, &narrow);

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let analysis = blackboard.support_analysis().unwrap();

        assert!(
            analysis.candidates.is_empty(),
            "a region wholly covered by the layer below it overhangs nothing, so it \
             must yield no candidates; got {:?}",
            analysis.candidates
        );
    }

    #[test]
    fn straight_column_yields_no_support_candidates() {
        // Regression pin for packet 224 RC-0: this stage previously emitted one
        // candidate per non-empty region per layer with no overhang detection
        // whatsoever, so a straight column produced support candidates at every
        // layer. Identical footprints must now produce none.
        let polygon = square(1.0, 2.0, 3.0);
        let mut blackboard = blackboard_with_stack(&polygon, &polygon);

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let analysis = blackboard.support_analysis().unwrap();

        assert!(
            analysis.candidates.is_empty(),
            "a straight column has no overhang and must yield no candidates, got {:?}",
            analysis.candidates
        );
        // Occupancy and termination are independent of contact detection and
        // must still be populated.
        assert_eq!(analysis.model_occupancy.len(), 2);
        assert_eq!(analysis.termination_surfaces.len(), 1);
    }

    /// F-2 regression pin. `support_threshold_angle` is CLI-bound, so
    /// `resolve_*` routes it to the typed field and never to `extensions`. This
    /// stage used to read `extensions` only, so it fell through to a hardcoded
    /// 45.0 on every slice and the user's configured angle was never applied.
    ///
    /// Asserts both halves: the default is the canonical 30.0 (OrcaSlicer
    /// `PrintConfig.cpp` `support_threshold_angle`, `ConfigOptionInt(30)`), and
    /// a configured value reaches the detector rather than the default.
    #[test]
    fn configured_threshold_angle_reaches_detection() {
        let polygon = square(1.0, 2.0, 3.0);

        let mut blackboard = blackboard_with_stack(&polygon, &polygon);
        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        assert_eq!(
            blackboard
                .support_analysis()
                .unwrap()
                .shared_settings
                .get("support_threshold_angle_deg"),
            Some(&"30".to_string()),
            "default must be the canonical 30 deg, owned by the ResolvedConfig macro line"
        );

        let mut blackboard = blackboard_with_stack(&polygon, &polygon);
        let config = ResolvedConfig {
            support_enabled: true,
            support_threshold_angle: 12.5,
            ..ResolvedConfig::default()
        };
        commit_support_analysis_builtin(&mut blackboard, &config).unwrap();
        assert_eq!(
            blackboard
                .support_analysis()
                .unwrap()
                .shared_settings
                .get("support_threshold_angle_deg"),
            Some(&"12.5".to_string()),
            "the configured typed field must reach detection; reading `extensions`              instead silently pinned this to the default"
        );
    }

    #[test]
    fn configured_bridge_no_support_removes_region_bridge_contacts() {
        let lower = square(1.0, 2.0, 3.0);
        let upper = square(0.0, 1.0, 5.0);
        let bridge = vec![square(0.0, 1.0, 1.0)];

        let mut disabled = blackboard_with_stack_and_bridge(&lower, &upper, bridge.clone());
        commit_support_analysis_builtin(
            &mut disabled,
            &ResolvedConfig {
                support_enabled: true,
                bridge_no_support: false,
                ..ResolvedConfig::default()
            },
        )
        .unwrap();
        let disabled_geometry = &disabled.support_analysis().unwrap().candidates[0].geometry;
        assert!(
            !intersection_ex(disabled_geometry, &bridge).is_empty(),
            "bridge contacts must remain when bridge_no_support is disabled"
        );

        let mut enabled = blackboard_with_stack_and_bridge(&lower, &upper, bridge.clone());
        commit_support_analysis_builtin(
            &mut enabled,
            &ResolvedConfig {
                support_enabled: true,
                bridge_no_support: true,
                ..ResolvedConfig::default()
            },
        )
        .unwrap();
        let enabled_geometry = &enabled.support_analysis().unwrap().candidates[0].geometry;
        assert!(
            intersection_ex(enabled_geometry, &bridge).is_empty(),
            "configured bridge_no_support must remove the bridge region from contacts"
        );
    }

    #[test]
    fn support_analysis_uses_region_map_family_precedence() {
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 1);
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: global_layers(2),
                ..LayerPlanIR::default()
            }))
            .unwrap();
        blackboard
            // Family assignment is keyed off candidates, and candidates are now
            // support contacts, so each region needs a genuine overhang: layer 1
            // is wider than layer 0.
            .commit_slice_ir(Arc::new(
                [(0_u32, 1.0_f32), (1_u32, 2.0_f32)]
                    .into_iter()
                    .map(|(global_layer_index, size)| SliceIR {
                        global_layer_index,
                        regions: (3..=5)
                            .map(|region_id| SlicedRegion {
                                object_id: "object".to_string(),
                                region_id,
                                polygons: vec![square(0.0, 0.0, size)],
                                ..SlicedRegion::default()
                            })
                            .collect(),
                        ..SliceIR::default()
                    })
                    .collect::<Vec<_>>(),
            ))
            .unwrap();

        let mut region_map = RegionMapIR::default();
        let canonical_tree = ResolvedConfig {
            extensions: [(
                "support_family".to_string(),
                ConfigValue::String("tree".to_string()),
            )]
            .into_iter()
            .collect(),
            ..ResolvedConfig::default()
        };
        let alias_override = ResolvedConfig {
            extensions: [
                (
                    "support_family".to_string(),
                    ConfigValue::String("tree".to_string()),
                ),
                (
                    "support_type".to_string(),
                    ConfigValue::String("normal(auto)".to_string()),
                ),
            ]
            .into_iter()
            .collect(),
            ..ResolvedConfig::default()
        };
        let enum_tree = ResolvedConfig {
            support_type: slicer_ir::SupportType::TreeAuto,
            ..ResolvedConfig::default()
        };
        for (region_id, config) in [(3, canonical_tree), (4, alias_override), (5, enum_tree)] {
            let config_id = region_map.intern_config(config);
            // Family is resolved at the contact layer, so the map must carry the
            // region on every layer it exists on — as a production region map does.
            for global_layer_index in 0..=1 {
                region_map.entries.insert(
                    RegionKey {
                        global_layer_index,
                        object_id: "object".to_string(),
                        region_id,
                        variant_chain: Vec::new(),
                    },
                    RegionPlan {
                        config: config_id,
                        ..RegionPlan::default()
                    },
                );
            }
        }
        blackboard.commit_region_map(Arc::new(region_map)).unwrap();

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let assignments = &blackboard.support_analysis().unwrap().family_assignments;
        assert_eq!(
            assignments[&SupportSourceKey {
                object_id: String::from("object"),
                region_id: 3,
                variant_chain: Vec::new(),
            }],
            "tree"
        );
        assert_eq!(
            assignments[&SupportSourceKey {
                object_id: String::from("object"),
                region_id: 4,
                variant_chain: Vec::new(),
            }],
            "traditional"
        );
        assert_eq!(
            assignments[&SupportSourceKey {
                object_id: String::from("object"),
                region_id: 5,
                variant_chain: Vec::new(),
            }],
            "tree"
        );
    }

    /// F-44: a painted region reaches the committed slice under the
    /// paint-variant encoding of its base id, while the region map keys it by
    /// the decoded base id plus the same **non-empty** `variant_chain`. The
    /// stage derives that exact PREPASS address from the committed
    /// `SlicedRegion` (`region_map_key_for_sliced_region`) — no smallest-chain
    /// fallback — or it records "traditional" for a region the executor routes
    /// to the tree planner.
    #[test]
    fn support_analysis_resolves_painted_region_family_via_variant_chain() {
        let chain = vec![(
            "support_paint".to_string(),
            slicer_ir::slice_ir::PaintValue::Flag(true),
        )];
        let painted_region_id =
            slicer_core::algos::paint_segmentation::paint_variant_region_id(7, &chain);
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 1);
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: global_layers(2),
                ..LayerPlanIR::default()
            }))
            .unwrap();
        blackboard
            .commit_slice_ir(Arc::new(
                [(0_u32, 1.0_f32), (1_u32, 2.0_f32)]
                    .into_iter()
                    .map(|(global_layer_index, size)| SliceIR {
                        global_layer_index,
                        regions: vec![SlicedRegion {
                            object_id: "object".to_string(),
                            region_id: painted_region_id,
                            variant_chain: chain.clone(),
                            polygons: vec![square(0.0, 0.0, size)],
                            ..SlicedRegion::default()
                        }],
                        ..SliceIR::default()
                    })
                    .collect::<Vec<_>>(),
            ))
            .unwrap();

        let mut region_map = RegionMapIR::default();
        let config_id = region_map.intern_config(ResolvedConfig {
            support_type: slicer_ir::SupportType::TreeAuto,
            ..ResolvedConfig::default()
        });
        for global_layer_index in 0..=1 {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index,
                    object_id: "object".to_string(),
                    region_id: 7,
                    // Painted: the only entry for this region carries a
                    // non-empty chain, exactly as RegionMapping emits it.
                    variant_chain: chain.clone(),
                },
                RegionPlan {
                    config: config_id,
                    ..RegionPlan::default()
                },
            );
        }
        blackboard.commit_region_map(Arc::new(region_map)).unwrap();

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let assignments = &blackboard.support_analysis().unwrap().family_assignments;
        assert_eq!(
            assignments[&SupportSourceKey {
                object_id: String::from("object"),
                region_id: painted_region_id,
                variant_chain: chain,
            }],
            "tree"
        );
    }

    /// The I3 witness: exact PREPASS config addresses are captured once from the
    /// actual committed `SlicedRegion`s and used separately from the SOURCE
    /// identity the analysis stores.
    ///
    /// Two sibling regions share base region 7 on the same layer and carry
    /// identical geometry, distinguished only by their exact ordered chains;
    /// the region map carries their decoded-base addresses with different
    /// families and only one sibling's address config is `normal(auto)`. A
    /// parameter-modifier child inherits a non-empty chain and has no contact at
    /// all. If config resolution looked up SOURCE ids instead of the decoded
    /// address, reused one sibling's chain for the other (smallest-chain or
    /// sibling fallback), substituted the run config, or normalized a modifier
    /// SOURCE id, these independently expected families, candidate cardinality,
    /// occupancy keys and territory rows cannot all hold.
    #[test]
    fn support_analysis_preserves_source_identity_and_exact_normalized_config_address() {
        let chain_a = vec![
            ("material".to_string(), PaintValue::ToolIndex(1)),
            ("density".to_string(), PaintValue::Scalar(0.5)),
        ];
        let chain_b = vec![("material".to_string(), PaintValue::ToolIndex(1))];
        let source_a = slicer_core::algos::paint_segmentation::paint_variant_region_id(7, &chain_a);
        let source_b = slicer_core::algos::paint_segmentation::paint_variant_region_id(7, &chain_b);
        assert_ne!(
            source_a, source_b,
            "ordered sibling chains mint distinct SOURCE ids"
        );

        // The parameter modifier that owns the no-contact sub-region child.
        let parameter_box = modifier_box(0.5, 0.5, 2.5, 2.5);
        let footprint = slicer_core::slice_mesh_ex(&parameter_box, &[0.0])
            .into_iter()
            .next()
            .expect("parameter modifier slices at z = 0");
        assert!(!footprint.is_empty());
        // `region_partition::split_modifier_sub_regions_for_prepass` encodes the
        // parent's raw SOURCE id and the child inherits the parent's chain.
        let child_id = slicer_ir::modifier_sub_region_id(source_a, "object", &footprint);

        let mut blackboard = Blackboard::new(
            Arc::new(mesh_with_modifiers(&[("parameter", parameter_box)])),
            2,
        );
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: global_layers(2),
                ..LayerPlanIR::default()
            }))
            .unwrap();
        let child_region = || SlicedRegion {
            object_id: "object".to_string(),
            region_id: child_id,
            variant_chain: chain_a.clone(),
            // No contact: an empty cross-section still resolves and publishes
            // its family from the committed origin.
            ..SlicedRegion::default()
        };
        blackboard
            .commit_slice_ir(Arc::new(vec![
                SliceIR {
                    global_layer_index: 0,
                    regions: vec![
                        SlicedRegion {
                            object_id: "object".to_string(),
                            region_id: 7,
                            polygons: vec![square(1.0, 2.0, 3.0)],
                            ..SlicedRegion::default()
                        },
                        child_region(),
                    ],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 1,
                    regions: vec![
                        SlicedRegion {
                            object_id: "object".to_string(),
                            region_id: source_a,
                            variant_chain: chain_a.clone(),
                            polygons: vec![square(0.0, 1.0, 5.0)],
                            ..SlicedRegion::default()
                        },
                        SlicedRegion {
                            object_id: "object".to_string(),
                            region_id: source_b,
                            variant_chain: chain_b.clone(),
                            polygons: vec![square(0.0, 1.0, 5.0)],
                            ..SlicedRegion::default()
                        },
                        child_region(),
                    ],
                    ..SliceIR::default()
                },
            ]))
            .unwrap();

        let mut region_map = RegionMapIR::default();
        let config_a = region_map.intern_config(ResolvedConfig {
            // Typed default `normal(auto)`: the auto half of the placement axis.
            extensions: [(
                "support_family".to_string(),
                ConfigValue::String("tree".to_string()),
            )]
            .into_iter()
            .collect(),
            ..ResolvedConfig::default()
        });
        let config_b = region_map.intern_config(ResolvedConfig {
            support_type: SupportType::NormalManual,
            ..ResolvedConfig::default()
        });
        let config_child = region_map.intern_config(ResolvedConfig {
            support_type: SupportType::TreeManual,
            ..ResolvedConfig::default()
        });
        for (global_layer_index, region_id, variant_chain, config) in [
            (1, 7, chain_a.clone(), config_a),
            (1, 7, chain_b.clone(), config_b),
            (0, child_id, chain_a.clone(), config_child),
            (1, child_id, chain_a.clone(), config_child),
        ] {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index,
                    object_id: "object".to_string(),
                    region_id,
                    variant_chain,
                },
                RegionPlan {
                    config,
                    ..RegionPlan::default()
                },
            );
        }
        blackboard.commit_region_map(Arc::new(region_map)).unwrap();

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let analysis = blackboard.support_analysis().unwrap();

        // Candidate routing: identical geometry, yet only the auto sibling's own
        // decoded-base address resolves to `normal(auto)`. Run-config fallback,
        // the other sibling's entry or its SOURCE key changes this cardinality.
        assert_eq!(
            analysis.candidates.len(),
            1,
            "exactly the normal(auto) sibling emits a contact"
        );
        let candidate = &analysis.candidates[0];
        assert_eq!(candidate.source.global_layer_index, 1);
        assert_eq!(
            candidate.source.region_id, source_a,
            "candidate keeps the minted SOURCE id, not the decoded map-space base"
        );
        assert_eq!(
            candidate.source.variant_chain, chain_a,
            "candidate keeps the sibling's exact ordered chain"
        );
        assert!(
            !candidate.geometry.is_empty(),
            "the auto sibling's contact payload is non-empty"
        );

        // Layered geometry keys keep SOURCE identity and ordered chains.
        let occupancy_a = SupportGeometryKey {
            global_support_layer_index: 1,
            object_id: "object".to_string(),
            region_id: source_a,
            variant_chain: chain_a.clone(),
        };
        let occupancy_b = SupportGeometryKey {
            global_support_layer_index: 1,
            object_id: "object".to_string(),
            region_id: source_b,
            variant_chain: chain_b.clone(),
        };
        assert_eq!(
            analysis.model_occupancy[&occupancy_a],
            vec![square(0.0, 1.0, 5.0)]
        );
        assert_eq!(
            analysis.model_occupancy[&occupancy_b],
            vec![square(0.0, 1.0, 5.0)]
        );
        assert_eq!(
            analysis.model_occupancy.len(),
            3,
            "substrate plus both siblings; neither sibling merges into the other"
        );
        assert!(
            !analysis.model_occupancy.contains_key(&SupportGeometryKey {
                global_support_layer_index: 1,
                object_id: "object".to_string(),
                region_id: 7,
                variant_chain: chain_a.clone(),
            }),
            "the map-space address never becomes a stored geometry key"
        );

        // Family assignments come from committed SOURCE origins — the
        // no-contact sibling and modifier child included — with exact identity.
        assert_eq!(
            analysis.family_assignments[&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: source_a,
                variant_chain: chain_a.clone(),
            }],
            "tree"
        );
        assert_eq!(
            analysis.family_assignments[&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: source_b,
                variant_chain: chain_b.clone(),
            }],
            "traditional",
            "the manual sibling has no contact but still resolves its own family"
        );
        assert_eq!(
            analysis.family_assignments[&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: child_id,
                variant_chain: chain_a.clone(),
            }],
            "tree",
            "modifier SOURCE id and inherited chain survive with no contact"
        );
        assert!(
            !analysis.family_assignments.contains_key(&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: 7,
                variant_chain: chain_a.clone(),
            }),
            "the decoded address is config space, never assignment identity"
        );
        assert!(
            !analysis.family_assignments.contains_key(&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: 7,
                variant_chain: Vec::new(),
            }),
            "a committed origin without exact authority gains no default family"
        );
        assert!(
            !analysis.family_assignments.contains_key(&SupportSourceKey {
                object_id: "object".to_string(),
                region_id: source_a,
                variant_chain: chain_b.clone(),
            }),
            "a sibling's chain is never substituted"
        );

        // Territory: the modifier child is published once per committed layer
        // under its own SOURCE id + inherited chain, carrying the modifier
        // footprint — not a model square and not either sibling.
        assert_eq!(analysis.support_territory.len(), 2);
        for global_support_layer_index in 0..=1 {
            let key = SupportGeometryKey {
                global_support_layer_index,
                object_id: "object".to_string(),
                region_id: child_id,
                variant_chain: chain_a.clone(),
            };
            let territory = analysis
                .support_territory
                .get(&key)
                .expect("territory under the modifier child's SOURCE identity");
            assert_eq!(territory, &footprint);
            let xs: Vec<i64> = territory[0]
                .contour
                .points
                .iter()
                .map(|point| point.x)
                .collect();
            assert_eq!(
                (xs.iter().min().copied(), xs.iter().max().copied()),
                (
                    Some(Point2::from_mm(0.5, 0.0).x),
                    Some(Point2::from_mm(2.5, 0.0).x)
                ),
                "payload is the parameter modifier's footprint, not a model region"
            );
        }
    }

    // ---------------------------------------------------------------------
    // F-19: the auto/manual axis of canonical `support_type`.
    // ---------------------------------------------------------------------

    /// Axis-aligned box spanning `[x0,x1] x [y0,y1]` in mm over the full Z of
    /// both fixture layers (`global_layers(2)` puts them at 0.2 and 0.4 mm).
    fn modifier_box(x0: f32, y0: f32, x1: f32, y1: f32) -> slicer_ir::IndexedTriangleSet {
        use slicer_ir::{IndexedTriangleSet, Point3};
        let (z0, z1) = (-1.0_f32, 1.0_f32);
        let vertices = [
            (x0, y0, z0),
            (x1, y0, z0),
            (x1, y1, z0),
            (x0, y1, z0),
            (x0, y0, z1),
            (x1, y0, z1),
            (x1, y1, z1),
            (x0, y1, z1),
        ]
        .into_iter()
        .map(|(x, y, z)| Point3 { x, y, z })
        .collect();
        IndexedTriangleSet {
            vertices,
            indices: vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0,
                7, 3, 1, 2, 6, 1, 6, 5,
            ],
        }
    }

    /// A `MeshIR` for object `"object"` carrying the given `(subtype, box)`
    /// modifier volumes.
    fn mesh_with_modifiers(volumes: &[(&str, slicer_ir::IndexedTriangleSet)]) -> MeshIR {
        use slicer_ir::{ConfigDelta, ModifierKind, ModifierVolume, ObjectMesh};
        MeshIR {
            objects: vec![ObjectMesh {
                id: "object".to_string(),
                modifier_volumes: volumes
                    .iter()
                    .enumerate()
                    .map(|(index, (subtype, mesh))| {
                        let kind = match *subtype {
                            "support_enforcer" => ModifierKind::SupportEnforcer,
                            "support_blocker" => ModifierKind::SupportBlocker,
                            _ => ModifierKind::ParameterModifier,
                        };
                        ModifierVolume::new(
                            format!("mv-{index}"),
                            mesh.clone(),
                            ConfigDelta {
                                fields: [(
                                    "subtype".to_string(),
                                    ConfigValue::String((*subtype).to_string()),
                                )]
                                .into_iter()
                                .collect(),
                            },
                            0,
                            kind,
                        )
                    })
                    .collect(),
                ..ObjectMesh::default()
            }],
            ..MeshIR::default()
        }
    }

    /// Ticket 19: a parameter modifier that minted a family-assigned
    /// sub-region publishes its full cross-section as that sub-region's
    /// support territory, keyed by the same FNV id the region map carries.
    /// Enforcer / blocker volumes mint no sub-region and publish nothing.
    #[test]
    fn support_territory_publishes_modifier_footprint_under_minted_sub_region_id() {
        use slicer_ir::{ConfigDelta, ModifierKind, ModifierVolume};
        let parameter_mesh = modifier_box(0.5, 0.5, 2.5, 2.5);
        let mut mesh =
            mesh_with_modifiers(&[("support_enforcer", modifier_box(3.0, 3.0, 4.0, 4.0))]);
        mesh.objects[0].modifier_volumes.push(ModifierVolume::new(
            "normal-half".to_string(),
            parameter_mesh.clone(),
            ConfigDelta {
                fields: [(
                    "support_type".to_string(),
                    ConfigValue::String("normal(auto)".to_string()),
                )]
                .into_iter()
                .collect(),
            },
            0,
            ModifierKind::ParameterModifier,
        ));
        let (lower, upper) = overhang_stack();
        let mut blackboard = blackboard_with_stack_and_mesh(&lower, &upper, mesh);

        // The fixture slices sit at z = 0 (SliceIR default); the region map
        // must carry the sub-region minted from that same footprint.
        let footprint = slicer_core::slice_mesh_ex(&parameter_mesh, &[0.0])
            .into_iter()
            .next()
            .expect("modifier box slices at z = 0");
        assert!(!footprint.is_empty());
        let sub_region_id = slicer_ir::modifier_sub_region_id(3, "object", &footprint);
        // Tier-2 partitioning also mints the materialized child into the
        // committed slice; assignment publication iterates those committed
        // source origins, so this fixture commits the child that it maps.
        let mut slices = (**blackboard.slice_ir().unwrap()).clone();
        for slice in &mut slices {
            slice.regions.push(SlicedRegion {
                object_id: "object".to_string(),
                region_id: sub_region_id,
                variant_chain: Vec::new(),
                ..SlicedRegion::default()
            });
        }
        blackboard.replace_slice_ir(Arc::new(slices)).unwrap();
        let mut region_map = RegionMapIR::default();
        let tree = region_map.intern_config(ResolvedConfig {
            support_type: slicer_ir::SupportType::TreeAuto,
            ..ResolvedConfig::default()
        });
        let normal = region_map.intern_config(ResolvedConfig {
            support_type: slicer_ir::SupportType::NormalAuto,
            ..ResolvedConfig::default()
        });
        for (region_id, config) in [(3, tree), (sub_region_id, normal)] {
            for global_layer_index in 0..=1 {
                region_map.entries.insert(
                    RegionKey {
                        global_layer_index,
                        object_id: "object".to_string(),
                        region_id,
                        variant_chain: Vec::new(),
                    },
                    RegionPlan {
                        config,
                        ..RegionPlan::default()
                    },
                );
            }
        }
        blackboard.commit_region_map(Arc::new(region_map)).unwrap();

        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        let analysis = blackboard.support_analysis().unwrap();
        assert_eq!(
            analysis.family_assignments[&SupportSourceKey {
                object_id: String::from("object"),
                region_id: sub_region_id,
                variant_chain: Vec::new(),
            }],
            "traditional"
        );
        let mut keys: Vec<_> = analysis.support_territory.keys().cloned().collect();
        keys.sort_by_key(|key| key.global_support_layer_index);
        assert_eq!(
            keys,
            vec![
                SupportGeometryKey {
                    global_support_layer_index: 0,
                    object_id: "object".to_string(),
                    region_id: sub_region_id,
                    variant_chain: Vec::new(),
                },
                SupportGeometryKey {
                    global_support_layer_index: 1,
                    object_id: "object".to_string(),
                    region_id: sub_region_id,
                    variant_chain: Vec::new(),
                },
            ],
            "exactly the parameter modifier's sub-region, on every layer; never the base region or the enforcer"
        );
        for key in &keys {
            assert_eq!(
                analysis.support_territory[key], footprint,
                "territory must be the unclipped modifier cross-section"
            );
        }
        assert_eq!(
            analysis
                .shared_settings
                .get(SUPPORT_TERRITORY_CLEARANCE_KEY)
                .map(String::as_str),
            Some("0.4"),
            "default support_line_width (auto) resolves to the 0.4 mm nozzle"
        );
    }

    /// An object whose modifier minted no family-assigned sub-region (no
    /// region-map entry for it) publishes no territory at all.
    #[test]
    fn support_territory_absent_without_minted_sub_region() {
        let (lower, upper) = overhang_stack();
        let mut blackboard = blackboard_with_stack_and_mesh(
            &lower,
            &upper,
            mesh_with_modifiers(&[("support_enforcer", modifier_box(0.0, 1.0, 2.0, 3.0))]),
        );
        blackboard
            .commit_region_map(Arc::new(RegionMapIR::default()))
            .unwrap();
        commit_support_analysis_builtin(&mut blackboard, &support_enabled_config()).unwrap();
        assert!(blackboard
            .support_analysis()
            .unwrap()
            .support_territory
            .is_empty());
    }

    fn config_with_support_type(spelling: &str) -> ResolvedConfig {
        ResolvedConfig {
            extensions: [(
                "support_type".to_string(),
                ConfigValue::String(spelling.to_string()),
            )]
            .into_iter()
            .collect(),
            ..support_enabled_config()
        }
    }

    /// The overhanging stack from `support_analysis_populates_all_derivable_inputs`:
    /// layer 1 is a 5mm square overhanging a 3mm one on every side.
    fn overhang_stack() -> (ExPolygon, ExPolygon) {
        (square(1.0, 2.0, 3.0), square(0.0, 1.0, 5.0))
    }

    fn candidates_for(config: &ResolvedConfig, mesh: MeshIR) -> Vec<SupportCandidate> {
        let (lower, upper) = overhang_stack();
        let mut blackboard = blackboard_with_stack_and_mesh(&lower, &upper, mesh);
        commit_support_analysis_builtin(&mut blackboard, config).unwrap();
        blackboard.support_analysis().unwrap().candidates.clone()
    }

    /// Canonical `detect_overhangs` (`SupportMaterial.cpp`) gates its
    /// angle-thresholded branch on `support_type == stNormalAuto`, and the Orca
    /// `support_type` tooltip is explicit: "If Normal (manual) or Tree (manual)
    /// is selected, only support enforcers are generated."
    ///
    /// Before F-19 `SupportType` had no auto/manual axis at all, so this
    /// genuinely-overhanging stack produced an auto-detected candidate under
    /// every `support_type` value.
    #[test]
    fn manual_support_type_emits_no_auto_detected_candidate() {
        // Control: the same fixture under `normal(auto)` does overhang.
        assert!(
            !candidates_for(&config_with_support_type("normal(auto)"), MeshIR::default())
                .is_empty(),
            "fixture must overhang under normal(auto), or the manual assertion proves nothing"
        );
        for manual in ["normal(manual)", "tree(manual)"] {
            assert!(
                candidates_for(&config_with_support_type(manual), MeshIR::default()).is_empty(),
                "{manual} must emit no auto-detected candidate without an enforcer"
            );
        }
    }

    /// Manual mode still supports enforcer-covered geometry, and only that
    /// geometry.
    #[test]
    fn manual_support_type_emits_enforcer_driven_candidate() {
        let enforcer = square(0.0, 1.0, 2.0);
        let candidates = candidates_for(
            &config_with_support_type("tree(manual)"),
            mesh_with_modifiers(&[("support_enforcer", modifier_box(0.0, 1.0, 2.0, 3.0))]),
        );
        assert_eq!(
            candidates.len(),
            1,
            "one enforcer over one overhanging layer yields one candidate"
        );
        let candidate = &candidates[0];
        assert_eq!(candidate.source.global_layer_index, 1);
        assert!(
            candidate.enforced,
            "enforcer-driven candidate must be flagged"
        );
        assert!(!candidate.blocked);
        assert!(
            difference_ex(&candidate.geometry, &[enforcer]).is_empty(),
            "manual candidates must not extend beyond the enforcer footprint"
        );
    }

    #[test]
    fn auto_support_type_unions_enforcer_contacts_with_thresholded() {
        // The enforcer reaches a shallow 0.2mm edge overhang, while the other
        // sides of the upper layer remain angle-thresholded contacts.
        let (lower, upper) = overhang_stack();
        let mesh = mesh_with_modifiers(&[("support_enforcer", modifier_box(0.8, 2.5, 1.0, 3.5))]);
        let mut blackboard = blackboard_with_stack_and_mesh(&lower, &upper, mesh);

        commit_support_analysis_builtin(&mut blackboard, &config_with_support_type("normal(auto)"))
            .unwrap();
        let candidates = &blackboard.support_analysis().unwrap().candidates;
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].enforced);
        assert!(
            !intersection_ex(&candidates[0].geometry, &[square(0.8, 2.5, 0.2)]).is_empty(),
            "auto mode must retain the enforcer-derived contact"
        );
    }

    /// Canonical `detect_overhangs` step 3 subtracts the blocker set from the
    /// contact region. The producer used to pass `&[]` for that parameter.
    #[test]
    fn auto_support_type_subtracts_blockers() {
        let candidates = candidates_for(
            &config_with_support_type("normal(auto)"),
            // Covers the whole layer-1 footprint, so nothing survives.
            mesh_with_modifiers(&[("support_blocker", modifier_box(-1.0, 0.0, 6.0, 7.0))]),
        );
        assert!(
            candidates.is_empty(),
            "a blocker covering the whole overhang must remove every candidate"
        );
    }

    /// A blocker that only clips part of the overhang leaves a candidate, and
    /// that candidate is flagged `blocked`.
    #[test]
    fn auto_support_type_flags_partially_blocked_candidate() {
        let candidates = candidates_for(
            &config_with_support_type("normal(auto)"),
            mesh_with_modifiers(&[("support_blocker", modifier_box(-1.0, 0.0, 1.0, 7.0))]),
        );
        assert_eq!(candidates.len(), 1);
        assert!(
            candidates[0].blocked,
            "candidate overlapping a blocker must be flagged"
        );
        assert!(!candidates[0].enforced);
        assert!(
            difference_ex(&candidates[0].geometry, &[square(1.0, 1.0, 5.0)]).is_empty(),
            "the blocked strip (x < 1mm) must be subtracted from the contact"
        );
    }

    /// The axis is a per-region setting: a region map may give two regions of
    /// the same object different `support_type` values, and the run config must
    /// not override them.
    #[test]
    fn auto_manual_axis_is_resolved_per_region() {
        let (lower, upper) = overhang_stack();
        let mut blackboard = blackboard_with_stack_and_mesh(&lower, &upper, MeshIR::default());
        let mut region_map = RegionMapIR::default();
        let manual = region_map.intern_config(config_with_support_type("tree(manual)"));
        for global_layer_index in 0..=1 {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index,
                    object_id: "object".to_string(),
                    region_id: 3,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: manual,
                    ..RegionPlan::default()
                },
            );
        }
        blackboard.commit_region_map(Arc::new(region_map)).unwrap();
        // The *run* config is auto; the region's own config is manual and wins.
        commit_support_analysis_builtin(&mut blackboard, &config_with_support_type("normal(auto)"))
            .unwrap();
        assert!(
            blackboard.support_analysis().unwrap().candidates.is_empty(),
            "a manual region config must suppress auto detection even under an auto run config"
        );
    }

    /// A frustum whose cross-section shrinks with Z: 10x10 mm at z = -1 and
    /// 4x4 mm at z = +1. A print-plane slice is therefore distinguishable from
    /// the midpoint slice by area alone.
    fn tapered_frustum() -> slicer_ir::IndexedTriangleSet {
        use slicer_ir::{IndexedTriangleSet, Point3};
        let vertices = [
            (-5.0_f32, -5.0_f32, -1.0_f32),
            (5.0, -5.0, -1.0),
            (5.0, 5.0, -1.0),
            (-5.0, 5.0, -1.0),
            (-2.0, -2.0, 1.0),
            (2.0, -2.0, 1.0),
            (2.0, 2.0, 1.0),
            (-2.0, 2.0, 1.0),
        ]
        .into_iter()
        .map(|(x, y, z)| Point3 { x, y, z })
        .collect();
        IndexedTriangleSet {
            vertices,
            indices: vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0,
                7, 3, 1, 2, 6, 1, 6, 5,
            ],
        }
    }

    #[test]
    fn print_plane_occupancy_is_one_entry_per_object_and_layer_at_the_print_plane() {
        use slicer_ir::{ObjectMesh, SupportAnalysisPrintPlaneEntry};

        let mesh = MeshIR {
            objects: vec![ObjectMesh {
                id: "object".to_string(),
                mesh: tapered_frustum(),
                ..ObjectMesh::default()
            }],
            ..MeshIR::default()
        };
        // Two regions on each layer must not duplicate the object-wide section.
        let slices = vec![
            SliceIR {
                global_layer_index: 0,
                z: 0.2,
                regions: vec![
                    SlicedRegion {
                        object_id: "object".to_string(),
                        region_id: 0,
                        polygons: vec![square(0.0, 0.0, 1.0)],
                        ..SlicedRegion::default()
                    },
                    SlicedRegion {
                        object_id: "object".to_string(),
                        region_id: 1,
                        polygons: vec![square(2.0, 0.0, 1.0)],
                        ..SlicedRegion::default()
                    },
                ],
                ..SliceIR::default()
            },
            SliceIR {
                global_layer_index: 1,
                z: 0.4,
                regions: vec![SlicedRegion {
                    object_id: "object".to_string(),
                    region_id: 0,
                    polygons: vec![square(0.0, 0.0, 1.0)],
                    ..SlicedRegion::default()
                }],
                ..SliceIR::default()
            },
        ];

        let entries = collect_print_plane_occupancy(&mesh, &slices);
        assert_eq!(
            entries.len(),
            2,
            "one entry per (object, layer), no region copies"
        );
        assert_eq!(entries[0].global_support_layer_index, 0);
        assert_eq!(entries[1].global_support_layer_index, 1);
        assert!(entries.iter().all(|entry| entry.object_id == "object"));

        // The payload is the mesh cross-section at the layer's print plane, not
        // the per-region midpoint polygons the slice carries.
        let object = &mesh.objects[0];
        let world = slicer_core::algos::prepass_slice::object_world_mesh(object);
        for (index, zone) in [(0, 0.2_f32), (1, 0.4_f32)] {
            let expected = slicer_core::slice_mesh_ex(&world, &[zone])
                .into_iter()
                .next()
                .unwrap();
            assert_eq!(
                entries[index].polygons, expected,
                "entry {index} must be the exact cross-section at z = {zone}"
            );
        }
        // Areas shrink with Z, so print-plane sampling is distinguishable from
        // the midpoint sample (which would repeat one of the two areas).
        let area = |entry: &SupportAnalysisPrintPlaneEntry| {
            entry
                .polygons
                .iter()
                .map(|polygon| {
                    let points = &polygon.contour.points;
                    let mut sum = 0_i128;
                    for (i, point) in points.iter().enumerate() {
                        let next = &points[(i + 1) % points.len()];
                        sum += point.x as i128 * next.y as i128 - next.x as i128 * point.y as i128;
                    }
                    (sum as f64 / 2.0 * 1e-8).abs()
                })
                .sum::<f64>()
        };
        assert!(
            area(&entries[0]) > area(&entries[1]) + 1.0,
            "the frustum must narrow between the two print planes: {} vs {}",
            area(&entries[0]),
            area(&entries[1])
        );
    }

    #[test]
    fn t191_multi_region_layer_union_prevents_spurious_cross_region_contact() {
        // Layer 0 has two adjacent regions (region 1 and region 2) that together
        // cover [0, 10] x [0, 4]. Layer 1 has a single region (region 2) covering
        // the exact same union [0, 10] x [0, 4]. Under parallel `SA-2` union,
        // layer 1 sits squarely on layer 0's object union and must emit 0 contacts.
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 2);
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: vec![
                    GlobalLayer {
                        index: 0,
                        z: 0.2,
                        ..GlobalLayer::default()
                    },
                    GlobalLayer {
                        index: 1,
                        z: 0.4,
                        ..GlobalLayer::default()
                    },
                ],
                ..LayerPlanIR::default()
            }))
            .unwrap();
        blackboard
            .commit_slice_ir(Arc::new(vec![
                SliceIR {
                    global_layer_index: 0,
                    z: 0.2,
                    regions: vec![
                        SlicedRegion {
                            object_id: "obj".to_string(),
                            region_id: 1,
                            polygons: vec![rect_xy(0.0, 0.0, 5.0, 4.0)],
                            ..SlicedRegion::default()
                        },
                        SlicedRegion {
                            object_id: "obj".to_string(),
                            region_id: 2,
                            polygons: vec![rect_xy(5.0, 0.0, 10.0, 4.0)],
                            ..SlicedRegion::default()
                        },
                    ],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 1,
                    z: 0.4,
                    regions: vec![SlicedRegion {
                        object_id: "obj".to_string(),
                        region_id: 2,
                        polygons: vec![rect_xy(0.0, 0.0, 10.0, 4.0)],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
            ]))
            .unwrap();

        commit_support_analysis_builtin(&mut blackboard, &config_with_support_type("normal(auto)"))
            .unwrap();
        let sa = blackboard.support_analysis().unwrap();
        assert!(
            sa.candidates.is_empty(),
            "layer 1 covered by multi-region layer 0 union must emit zero contacts"
        );
    }

    fn rect_xy(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(min_x, min_y),
                    Point2::from_mm(max_x, min_y),
                    Point2::from_mm(max_x, max_y),
                    Point2::from_mm(min_x, max_y),
                ],
            },
            holes: Vec::new(),
        }
    }

    fn dense_ngon(cx: f32, cy: f32, r: f32, sides: usize) -> ExPolygon {
        let mut points = Vec::with_capacity(sides);
        for i in 0..sides {
            let angle = std::f32::consts::TAU * (i as f32) / (sides as f32);
            points.push(Point2::from_mm(cx + r * angle.cos(), cy + r * angle.sin()));
        }
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    }

    #[test]
    fn t191_lpt_scheduling_preserves_canonical_candidate_order_and_empty_modifier_flags() {
        // Build 4 layers where layer 3 has a very dense overhang polygon (high
        // LPT weight -> scheduled FIRST) and layer 1 has a simple 4-vertex
        // overhang (low LPT weight -> scheduled LAST), plus two objects in
        // reverse SliceIR insertion order. Committed candidates must still be in
        // exact ascending `(layer_index, object_id, region_id)` order with
        // sequential ids `0, 1, ...`, and empty modifier flags must be `false`.
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 4);
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: (0..4)
                    .map(|idx| GlobalLayer {
                        index: idx,
                        z: (idx + 1) as f32 * 0.2,
                        ..GlobalLayer::default()
                    })
                    .collect(),
                ..LayerPlanIR::default()
            }))
            .unwrap();
        blackboard
            .commit_slice_ir(Arc::new(vec![
                SliceIR {
                    global_layer_index: 0,
                    z: 0.2,
                    regions: vec![
                        SlicedRegion {
                            object_id: "obj_b".to_string(),
                            region_id: 0,
                            polygons: vec![rect_xy(0.0, 0.0, 2.0, 2.0)],
                            ..SlicedRegion::default()
                        },
                        SlicedRegion {
                            object_id: "obj_a".to_string(),
                            region_id: 0,
                            polygons: vec![rect_xy(0.0, 0.0, 2.0, 2.0)],
                            ..SlicedRegion::default()
                        },
                    ],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 1,
                    z: 0.4,
                    regions: vec![
                        SlicedRegion {
                            object_id: "obj_b".to_string(),
                            region_id: 0,
                            polygons: vec![rect_xy(-4.0, 0.0, 6.0, 2.0)],
                            ..SlicedRegion::default()
                        },
                        SlicedRegion {
                            object_id: "obj_a".to_string(),
                            region_id: 0,
                            polygons: vec![rect_xy(-4.0, 0.0, 6.0, 2.0)],
                            ..SlicedRegion::default()
                        },
                    ],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 2,
                    z: 0.6,
                    regions: vec![SlicedRegion {
                        object_id: "obj_a".to_string(),
                        region_id: 0,
                        polygons: vec![dense_ngon(1.0, 1.0, 1.0, 128)],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 3,
                    z: 0.8,
                    regions: vec![SlicedRegion {
                        object_id: "obj_a".to_string(),
                        region_id: 0,
                        polygons: vec![dense_ngon(1.0, 1.0, 8.0, 256)],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
            ]))
            .unwrap();

        commit_support_analysis_builtin(&mut blackboard, &config_with_support_type("normal(auto)"))
            .unwrap();
        let sa = blackboard.support_analysis().unwrap();
        let order: Vec<(u64, u32, &str, u64)> = sa
            .candidates
            .iter()
            .map(|c| {
                (
                    c.id,
                    c.source.global_layer_index,
                    c.source.object_id.as_str(),
                    c.source.region_id,
                )
            })
            .collect();
        assert_eq!(
            order,
            vec![(0, 1, "obj_a", 0), (1, 1, "obj_b", 0), (2, 3, "obj_a", 0)],
            "LPT scheduling must preserve canonical (layer, object, region) order and sequential ids"
        );
        // SA-3: with no modifier volumes, enforced/blocked flags are false on every candidate.
        assert!(sa.candidates.iter().all(|c| !c.enforced && !c.blocked));
    }

    #[test]
    fn t191_enable_support_false_is_structurally_inert() {
        let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 2);
        blackboard
            .commit_layer_plan(Arc::new(LayerPlanIR {
                global_layers: vec![
                    GlobalLayer {
                        index: 0,
                        z: 0.2,
                        ..GlobalLayer::default()
                    },
                    GlobalLayer {
                        index: 1,
                        z: 0.4,
                        ..GlobalLayer::default()
                    },
                ],
                ..LayerPlanIR::default()
            }))
            .unwrap();
        blackboard
            .commit_slice_ir(Arc::new(vec![
                SliceIR {
                    global_layer_index: 0,
                    z: 0.2,
                    regions: vec![SlicedRegion {
                        object_id: "obj".to_string(),
                        region_id: 0,
                        polygons: vec![rect_xy(0.0, 0.0, 2.0, 2.0)],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
                SliceIR {
                    global_layer_index: 1,
                    z: 0.4,
                    regions: vec![SlicedRegion {
                        object_id: "obj".to_string(),
                        region_id: 0,
                        polygons: vec![rect_xy(-5.0, 0.0, 7.0, 2.0)],
                        ..SlicedRegion::default()
                    }],
                    ..SliceIR::default()
                },
            ]))
            .unwrap();

        let cfg = ResolvedConfig {
            support_enabled: false,
            ..ResolvedConfig::default()
        };
        commit_support_analysis_builtin(&mut blackboard, &cfg).unwrap();
        let sa = blackboard.support_analysis().unwrap();
        assert!(sa.candidates.is_empty());
        assert!(sa.print_plane_occupancy.is_empty());
        assert!(sa.model_occupancy.is_empty());
        assert!(sa.cantilever_surfaces.is_empty());
    }
}
