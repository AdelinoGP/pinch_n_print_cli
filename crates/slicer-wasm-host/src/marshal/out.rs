//! IR-marshalling output converters.
//!
//! Converts guest-accumulated output structs into slicer-ir types.
//! Moved here from `host.rs` / `dispatch.rs` in packet 113 (ADR-0021).
//!
//! No external runtime crate imports are permitted in this module (AC-2).

use slicer_ir::GCodeCommand;

use crate::host::RegionKey;
use crate::marshal::accumulators::{
    GcodeCommandCollected, InfillOutputCollected, PerimeterOutputCollected,
    SlicePostprocessCollected, SupportOutputCollected,
};
use crate::marshal::leaf::{
    convert_extrusion_path, convert_extrusion_role, convert_paint_value, convert_wall_loop,
    wit_to_ir_expolygons,
};
use crate::marshal::origin::{MarshalError, OriginBucket, OriginId};

/// Lift an anchored event collection from the WIT representation without
/// scaling its canonical integer geometry coordinates.
pub fn convert_anchored_events(
    collection: &crate::host::layer_perimeters::slicer::ir_handles::ir_handles::OrderedEventCollection,
) -> Result<slicer_ir::OrderedEventCollection, String> {
    let events = collection
        .events
        .iter()
        .map(|event| {
            let geometry = match event.geometry {
                crate::host::layer_perimeters::slicer::ir_handles::ir_handles::AnchoredGeometryContract::Planar(z) =>
                    slicer_ir::AnchoredGeometryContract::Planar { z },
                crate::host::layer_perimeters::slicer::ir_handles::ir_handles::AnchoredGeometryContract::ZSpanning((min_z, max_z)) =>
                    slicer_ir::AnchoredGeometryContract::ZSpanning { min_z, max_z },
            };
            let entity = slicer_ir::AnchoredEntity {
                local_id: event.local_id,
                anchor_global_layer_index: event.anchor_global_layer_index,
                geometry,
                input_capabilities: event.input_capabilities.clone(),
                output_capabilities: event.output_capabilities.clone(),
                provenance: slicer_ir::AnchoredEntityProvenance {
                    requesting_feature: event.provenance.requesting_feature.clone(),
                    source_plan_entry: event.provenance.source_plan_entry.clone(),
                },
                path_points: event
                    .path_points
                    .iter()
                    .enumerate()
                    .map(|(index, point)| convert_anchored_point(point, index))
                    .collect::<Result<Vec<_>, _>>()?,
                role: convert_extrusion_role(&event.role),
            };
            Ok(entity)
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(slicer_ir::OrderedEventCollection {
        anchor_global_layer_index: collection.anchor_global_layer_index,
        events,
        runtime_hooks: slicer_ir::AnchoredEventRuntimeHooks {
            optimize_paths: collection.runtime_hooks.optimize_paths,
            account_cooling: collection.runtime_hooks.account_cooling,
            account_time: collection.runtime_hooks.account_time,
        },
    })
}

fn convert_anchored_point(
    point: &crate::host::layer_perimeters::slicer::types::geometry::Point3WithWidth,
    index: usize,
) -> Result<slicer_ir::Point3WithWidth, String> {
    let point = crate::marshal::leaf::convert_point(point, index)?;
    if point.width <= 0.0 {
        return Err(format!(
            "anchored entity point[{index}].width must be positive, got {}",
            point.width
        ));
    }
    if point.flow_factor <= 0.0 {
        return Err(format!(
            "anchored entity point[{index}].flow_factor must be positive, got {}",
            point.flow_factor
        ));
    }
    Ok(point)
}

/// Validate an anchored entity's path against its declared Z contract.
pub fn validate_anchored_entity_geometry(entity: &slicer_ir::AnchoredEntity) -> Result<(), String> {
    for point in &entity.path_points {
        let Some(z) = point.z.is_finite().then(|| slicer_ir::mm_to_units(point.z)) else {
            return Err(match entity.geometry {
                slicer_ir::AnchoredGeometryContract::Planar { .. } => {
                    "anchored entity planar z mismatch: path point Z is not finite".to_string()
                }
                slicer_ir::AnchoredGeometryContract::ZSpanning { .. } => {
                    "anchored entity z-span violation: path point Z is not finite".to_string()
                }
            });
        };
        match entity.geometry {
            slicer_ir::AnchoredGeometryContract::Planar { z: plane }
                if (z - plane).abs()
                    > slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS =>
            {
                return Err(format!(
                    "anchored entity planar z mismatch: path point Z {z} differs from plane {plane}"
                ));
            }
            slicer_ir::AnchoredGeometryContract::ZSpanning { min_z, max_z }
                if z < min_z - slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS
                    || z > max_z
                        + slicer_ir::AnchoredGeometryContract::COORDINATE_TOLERANCE_UNITS =>
            {
                return Err(format!(
                    "anchored entity z-span violation: path point Z {z} is outside [{min_z}, {max_z}]"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod anchored_events_tests {
    use super::*;
    use crate::host::layer_perimeters::slicer::ir_handles::ir_handles as wit;

    fn wit_entity(geometry: wit::AnchoredGeometryContract) -> wit::AnchoredEntity {
        // exhaustive: test-only WIT fixture intentionally names every contract field
        wit::AnchoredEntity {
            local_id: 7,
            anchor_global_layer_index: 2,
            geometry,
            input_capabilities: vec!["input".into()],
            output_capabilities: vec!["output".into()],
            provenance: wit::AnchoredEntityProvenance {
                requesting_feature: "feature".into(),
                source_plan_entry: "entry".into(),
            },
            // exhaustive: WIT boundary fixture must populate every transported point field
            path_points: vec![wit::Point3WithWidth {
                x: 1.0,
                y: 2.0,
                z: 0.3,
                width: 0.45,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            }],
            role: wit::ExtrusionRole::SupportMaterial,
        }
    }

    #[test]
    fn convert_anchored_events_preserves_integer_contracts() {
        let collection = wit::OrderedEventCollection {
            anchor_global_layer_index: 2,
            events: vec![
                wit_entity(wit::AnchoredGeometryContract::Planar(3000)),
                wit_entity(wit::AnchoredGeometryContract::ZSpanning((3000, 5000))),
            ],
            runtime_hooks: wit::AnchoredEventRuntimeHooks {
                optimize_paths: true,
                account_cooling: false,
                account_time: true,
            },
        };
        let converted = convert_anchored_events(&collection).unwrap();
        assert_eq!(
            converted.events[0].geometry,
            slicer_ir::AnchoredGeometryContract::Planar { z: 3000 }
        );
        assert_eq!(
            converted.events[1].geometry,
            slicer_ir::AnchoredGeometryContract::ZSpanning {
                min_z: 3000,
                max_z: 5000
            }
        );
    }

    #[test]
    fn convert_anchored_point_rejects_non_positive_width() {
        let mut entity = wit_entity(wit::AnchoredGeometryContract::Planar(3000));
        entity.path_points[0].width = 0.0;
        let collection = wit::OrderedEventCollection {
            anchor_global_layer_index: 2,
            events: vec![entity],
            runtime_hooks: wit::AnchoredEventRuntimeHooks {
                optimize_paths: false,
                account_cooling: false,
                account_time: false,
            },
        };

        assert!(convert_anchored_events(&collection)
            .unwrap_err()
            .contains("width must be positive"));
    }

    #[test]
    fn convert_anchored_point_rejects_non_positive_flow_factor() {
        let mut entity = wit_entity(wit::AnchoredGeometryContract::Planar(3000));
        entity.path_points[0].flow_factor = 0.0;
        let collection = wit::OrderedEventCollection {
            anchor_global_layer_index: 2,
            events: vec![entity],
            runtime_hooks: wit::AnchoredEventRuntimeHooks {
                optimize_paths: false,
                account_cooling: false,
                account_time: false,
            },
        };

        assert!(convert_anchored_events(&collection)
            .unwrap_err()
            .contains("flow_factor must be positive"));
    }

    #[test]
    fn validate_anchored_entity_geometry_rejects_both_contract_violations() {
        // exhaustive: test-only IR fixture intentionally names every contract field
        let planar = slicer_ir::AnchoredEntity {
            local_id: 1,
            anchor_global_layer_index: 0,
            geometry: slicer_ir::AnchoredGeometryContract::Planar { z: 3000 },
            input_capabilities: vec![],
            output_capabilities: vec![],
            provenance: slicer_ir::AnchoredEntityProvenance {
                requesting_feature: String::new(),
                source_plan_entry: String::new(),
            },
            path_points: vec![slicer_ir::Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.04,
                width: 0.45,
                flow_factor: 1.0,
                ..Default::default()
            }],
            role: slicer_ir::ExtrusionRole::SupportMaterial,
        };
        assert!(validate_anchored_entity_geometry(&planar)
            .unwrap_err()
            .contains("anchored entity planar z mismatch"));
        let spanning = slicer_ir::AnchoredEntity {
            geometry: slicer_ir::AnchoredGeometryContract::ZSpanning {
                min_z: 3000,
                max_z: 5000,
            },
            path_points: vec![slicer_ir::Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.06,
                width: 0.45,
                flow_factor: 1.0,
                ..Default::default()
            }],
            ..planar
        };
        assert!(validate_anchored_entity_geometry(&spanning)
            .unwrap_err()
            .contains("anchored entity z-span violation"));
    }
}

// ── infill_ir_to_prior_regions ───────────────────────────────────────────

/// Marshal the committed `InfillIR`'s region buckets into the WIT
/// `prior-infill-region` records passed to `run-infill-postprocess` as the
/// `prior-infill` parameter (ADR-0028 Option 1b). Read-only copies — the
/// `infill-output-builder` stays write-only.
pub fn infill_ir_to_prior_regions(
    infill: &slicer_ir::InfillIR,
) -> Vec<crate::host::PriorInfillRegion> {
    use crate::marshal::leaf::ir_to_wit_extrusion_path;
    infill
        .regions
        .iter()
        .map(|r| crate::host::PriorInfillRegion {
            object_id: r.object_id.clone(),
            region_id: r.region_id.to_string(),
            variant_chain: r
                .variant_chain
                .iter()
                .map(|(semantic, value)| {
                    (
                        semantic.clone(),
                        crate::marshal::leaf::ir_to_wit_paint_value(value),
                    )
                })
                .collect(),
            sparse_infill: r
                .sparse_infill
                .iter()
                .map(ir_to_wit_extrusion_path)
                .collect(),
            solid_infill: r
                .solid_infill
                .iter()
                .map(ir_to_wit_extrusion_path)
                .collect(),
            ironing: r.ironing.iter().map(ir_to_wit_extrusion_path).collect(),
            narrow_internal_solid_fill: r
                .narrow_internal_solid_fill
                .iter()
                .map(crate::marshal::leaf::ir_to_wit_expolygon)
                .collect(),
        })
        .collect()
}

// ── support_ir_to_prior_entries ───────────────────────────────────────────

/// Marshal the committed `SupportIR` entries into the WIT
/// `prior-support-entry` records passed to `run-support-postprocess` as the
/// `prior-support` parameter (ADR-0025 / layer-support-postprocess@2.0.0).
/// Read-only copies — the `support-output-builder` stays write-only.
pub fn support_ir_to_prior_entries(
    support: &slicer_ir::SupportIR,
) -> Vec<crate::host::PriorSupportEntry> {
    use crate::host::WitSupportRole;
    use crate::marshal::leaf::ir_to_wit_extrusion_path;
    support
        .entries
        .iter()
        .map(|entry| crate::host::PriorSupportEntry {
            family_id: entry.family_id.clone(),
            body_id: entry.body_id.clone(),
            demand_ids: entry.demand_ids.clone(),
            object_id: entry.object_id.clone(),
            region_id: entry.region_id.to_string(),
            role: match entry.role {
                slicer_ir::SupportRole::SupportBody => WitSupportRole::SupportBody,
                slicer_ir::SupportRole::TopInterface => WitSupportRole::TopInterface,
                slicer_ir::SupportRole::BottomInterface => WitSupportRole::BottomInterface,
                slicer_ir::SupportRole::Raft => WitSupportRole::Raft,
                slicer_ir::SupportRole::Ironing => WitSupportRole::Ironing,
            },
            paths: entry.paths.iter().map(ir_to_wit_extrusion_path).collect(),
            variant_chain: entry
                .variant_chain
                .iter()
                .map(|(semantic, value)| {
                    (
                        semantic.clone(),
                        crate::marshal::leaf::ir_to_wit_paint_value(value),
                    )
                })
                .collect(),
        })
        .collect()
}

// ── authored-coloring grant ──────────────────────────────────────────────

/// The claim a module must disclose in its manifest to be eligible for the
/// authored-coloring grant.
pub const AUTHORED_COLORING_CLAIM: &str = "claim:authored-coloring";

/// Pure two-sided grant predicate for authored per-path tool selection.
///
/// A module may author `ExtrusionPath3D::tool_index` for a region **only** when
/// both sides agree:
///
/// 1. **Module side (disclosure).** The module's manifest claims include
///    [`AUTHORED_COLORING_CLAIM`].
/// 2. **Config side (opt-in).** At least one fill-role claim this module
///    actually *holds* for the region is listed in the profile's
///    `fill_authored_coloring` key.
///
/// Disclosed-but-not-listed is denied; listed-but-not-disclosed is denied.
/// Total and panic-free: any empty input yields `false`.
pub fn authored_coloring_granted(
    held_fill_claims: &[String],
    fill_authored_coloring: &[String],
    disclosed_claims: &[String],
) -> bool {
    if !disclosed_claims
        .iter()
        .any(|c| c == AUTHORED_COLORING_CLAIM)
    {
        return false;
    }
    held_fill_claims
        .iter()
        .any(|held| fill_authored_coloring.iter().any(|listed| listed == held))
}

/// Per-dispatch authority for the authored-coloring strip performed at the
/// commit boundary in [`convert_infill_output`].
///
/// `granted_regions` holds the full [`OriginId`] for every region where
/// [`authored_coloring_granted`] returned `true` for the dispatching module.
/// Absence from the set is a denial — the default is deny.
///
/// `region_tools` carries the build-time host-only region tool (the exact
/// resolved `extensions["extruder"]` authority captured as
/// `SelectedLayerTarget::resolved_role_tool`) for committed full origins. It is
/// host metadata and is never surfaced through a module config view. Regions
/// whose chain already selects a paint-derived material tool are not inserted,
/// so the paint-over-extruder precedence cannot flip.
#[derive(Debug, Clone, Default)]
pub struct AuthoredColoringContext {
    /// Number of tools visible to the guest via the `tool-count` host function.
    /// Authored indices must be strictly less than this.
    pub tool_count: u32,
    /// Full origins, including ordered variant chains, the module is granted to color.
    pub granted_regions: std::collections::HashSet<OriginId>,
    /// Host-only resolved region tool per full origin, keyed by source identity.
    pub region_tools: std::collections::HashMap<OriginId, u32>,
}

impl AuthoredColoringContext {
    /// True when `path_tool` may be kept for the given region.
    fn allows(&self, origin: &OriginId, path_tool: u32) -> bool {
        path_tool < self.tool_count && self.granted_regions.contains(origin)
    }
}

/// Apply the authored-coloring grant and the host-only region tool to
/// committed infill regions.
///
/// Every `tool_index` that is not kept by an active grant (no context, region
/// not granted, or index out of range) loses its authored value, which means
/// "host resolves the region tool". A path left without a kept authored tool
/// is then attributed the context's host-only region tool for its origin when
/// one was supplied, so the build-time `resolved_role_tool` authority reaches
/// committed output instead of being re-resolved from the live region map at
/// invocation time. Absent origins keep `None`. This is never an error: an
/// ungranted module simply has no authored effect.
fn enforce_authored_coloring(
    regions: &mut [slicer_ir::InfillRegion],
    authored: Option<&AuthoredColoringContext>,
) {
    for region in regions.iter_mut() {
        let origin = OriginId {
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            variant_chain: region.variant_chain.clone(),
        };
        let host_tool = authored.and_then(|ctx| ctx.region_tools.get(&origin).copied());
        for path in region
            .sparse_infill
            .iter_mut()
            .chain(region.solid_infill.iter_mut())
            .chain(region.ironing.iter_mut())
        {
            let keep = match (path.tool_index, authored) {
                (Some(t), Some(ctx)) => ctx.allows(&origin, t),
                (Some(_), None) => false,
                // No authored tool: attribute the host-only region tool below.
                (None, _) => false,
            };
            path.tool_index = path.tool_index.filter(|_| keep).or(host_tool);
        }
    }
}

// ── convert_infill_output ────────────────────────────────────────────────

/// Convert collected infill output into a slicer-ir `InfillIR`.
///
/// All paths are validated for NaN/Inf. If any origin tag is `Some`, regions
/// are grouped by `(object_id, region_id)` in stable first-seen order via
/// `OriginBucket`. Untagged pushes in identity mode are a contract violation.
///
/// If no origin tags are recorded (legacy callers), all output is emitted as
/// one synthetic region for backward compatibility.
///
/// `authored` carries the authored-coloring authority for this dispatch. It is
/// the authoritative enforcement point for `ExtrusionPath3D::tool_index`:
/// any authored tool without an active grant (or out of range) is silently
/// stripped to `None` here, so downstream consumers see only validated values.
/// `None` means "no module is granted" — every authored tool is stripped.
/// A path with no kept authored tool is attributed the context's host-only
/// region tool for its origin when one is present, so the build-time
/// `resolved_role_tool` authority reaches committed output.
pub fn convert_infill_output(
    collected: &InfillOutputCollected,
    layer_index: u32,
    authored: Option<&AuthoredColoringContext>,
) -> Result<slicer_ir::InfillIR, String> {
    let sparse: Vec<_> = collected
        .sparse_paths
        .iter()
        .map(convert_extrusion_path)
        .collect::<Result<_, _>>()?;
    let solid: Vec<_> = collected
        .solid_paths
        .iter()
        .map(convert_extrusion_path)
        .collect::<Result<_, _>>()?;
    let ironing: Vec<_> = collected
        .ironing_paths
        .iter()
        .map(convert_extrusion_path)
        .collect::<Result<_, _>>()?;
    let raft_fill = collected.raft_fill.clone();

    let narrow_polygons = collected.narrow_internal_solid_fill.clone();

    let any_tagged = collected.sparse_path_origins.iter().any(Option::is_some)
        || collected.solid_path_origins.iter().any(Option::is_some)
        || collected.ironing_path_origins.iter().any(Option::is_some)
        || collected
            .narrow_internal_solid_fill_origins
            .iter()
            .any(Option::is_some);

    fn mint_infill_region(o: &OriginId) -> slicer_ir::InfillRegion {
        slicer_ir::InfillRegion {
            object_id: o.object_id.clone(),
            region_id: o.region_id,
            variant_chain: o.variant_chain.clone(),
            sparse_infill: Vec::new(),
            solid_infill: Vec::new(),
            ironing: Vec::new(),
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: Vec::new(),
        }
    }

    let mut bucket = OriginBucket::new(any_tagged, mint_infill_region);

    bucket
        .drain(
            "sparse_infill",
            sparse,
            &collected.sparse_path_origins,
            |r, p| {
                r.sparse_infill.push(p);
            },
        )
        .map_err(|e| infill_untagged_msg(e, "sparse_infill"))?;

    bucket
        .drain(
            "solid_infill",
            solid,
            &collected.solid_path_origins,
            |r, p| {
                r.solid_infill.push(p);
            },
        )
        .map_err(|e| infill_untagged_msg(e, "solid_infill"))?;

    bucket
        .drain(
            "ironing",
            ironing,
            &collected.ironing_path_origins,
            |r, p| {
                r.ironing.push(p);
            },
        )
        .map_err(|e| infill_untagged_msg(e, "ironing"))?;

    bucket
        .drain(
            "narrow_internal_solid_fill",
            narrow_polygons,
            &collected.narrow_internal_solid_fill_origins,
            |r, polygons| {
                r.narrow_internal_solid_fill
                    .extend(wit_to_ir_expolygons(&polygons));
            },
        )
        .map_err(|e| infill_untagged_msg(e, "narrow_internal_solid_fill"))?;

    let mut regions = bucket.into_regions();
    enforce_authored_coloring(&mut regions, authored);

    fn mint_raft_region(o: &OriginId) -> slicer_ir::slice_ir::InfillRaftRegion {
        slicer_ir::slice_ir::InfillRaftRegion {
            object_id: o.object_id.clone(),
            region_id: o.region_id,
            // The full SOURCE chain commits with the raft group; empty is only
            // the exact identity of a genuinely chain-less source.
            variant_chain: o.variant_chain.clone(),
            polygons: Vec::new(),
        }
    }
    let any_raft_tagged = collected.raft_fill_origins.iter().any(Option::is_some);
    let mut raft_bucket = OriginBucket::new(any_tagged || any_raft_tagged, mint_raft_region);
    raft_bucket
        .drain(
            "raft_fill",
            raft_fill,
            &collected.raft_fill_origins,
            |r, polygons| r.polygons.extend(wit_to_ir_expolygons(&polygons)),
        )
        .map_err(|e| infill_untagged_msg(e, "raft_fill"))?;
    let raft_regions = raft_bucket.into_regions();

    Ok(slicer_ir::InfillIR {
        schema_version: slicer_ir::CURRENT_INFILL_IR_SCHEMA_VERSION,
        global_layer_index: layer_index,
        regions,
        raft_regions,
    })
}

/// The `Layer::InfillPostProcess` replacement set for an invocation that ran
/// and re-emitted nothing: the **empty** set.
///
/// The stage's contract is replace-with-complete-re-emit (ADR-0028 §Amendment
/// Change 3): the module's output *is* the layer's whole infill set, so an
/// output of zero paths is a verdict — "no infill survives the re-clip" — not
/// an absence. Collapsing the two (returning `Ok(None)` for an all-empty
/// invocation) preserved the prior `InfillIR`, which on the affected layers is
/// the raw, unclipped emitter envelope the infill-linker had just rejected
/// (wayfinder perf-vs-orca ticket 37: 68.0% of classic Benchy's printed sparse
/// mm, 88.7% of one revived layer path outside the part cross-section).
///
/// The preservation rule for genuinely absent invocations is untouched: a stage
/// with zero registered modules, a region-split skip, or a missing component
/// never reaches the commit producer at all.
pub fn empty_infill_replacement(layer_index: u32) -> slicer_ir::InfillIR {
    slicer_ir::InfillIR {
        schema_version: slicer_ir::CURRENT_INFILL_IR_SCHEMA_VERSION,
        global_layer_index: layer_index,
        regions: Vec::new(),
        raft_regions: Vec::new(),
    }
}

/// Map a `MarshalError` to a human-readable string, preserving the old
/// untagged-push message for infill (no contract test asserts on this substring,
/// but keep it informative).
fn infill_untagged_msg(e: MarshalError, kind: &str) -> String {
    match e {
        MarshalError::UntaggedPayload { index, .. } => format!(
            "{kind} path[{index}] was emitted without an active perimeter source region; \
             guest must access a perimeter-region-view (object-id/region-id/wall-loops/infill-areas) \
             before pushing output for identity-preserving commit"
        ),
        other => String::from(other),
    }
}

// ── convert_support_output ───────────────────────────────────────────────

/// Convert collected support output into a slicer-ir `SupportIR`.
///
/// In identity mode, all three
/// collections (support, interface, raft) share a SINGLE `OriginBucket` so
/// that the first-seen origin order is global across all collections — matching
/// the original `group_by_origin` implementation that threaded a single
/// shared first-seen `order` list (keyed by `OriginId`) through all three
/// `group_by_origin` calls.
///
/// Concretely: if origin A appears first in `support_paths`, then
/// `interface_paths` with origins [B, A] will emit in shared order [A, B],
/// not in the per-collection order [B, A].
///
/// If no origin tags are recorded (legacy callers), output is passed through
/// in emission order.
pub fn convert_support_output(
    collected: &SupportOutputCollected,
    layer_index: u32,
) -> Result<slicer_ir::SupportIR, String> {
    convert_support_output_with_plan(collected, layer_index, None)
}

/// Convert support output while joining each origin to the committed plan.
pub fn convert_support_output_with_plan(
    collected: &SupportOutputCollected,
    layer_index: u32,
    plan: Option<&slicer_ir::SupportPlanIR>,
) -> Result<slicer_ir::SupportIR, String> {
    let support: Vec<_> = collected
        .support_paths
        .iter()
        .map(convert_extrusion_path)
        .collect::<Result<_, _>>()?;
    // The `is_top_interface` flag must survive: it is the only thing that
    // distinguishes a roof from a floor downstream, and dropping it collapsed
    // every interface path onto `SupportRole::TopInterface`, so
    // `SupportRole::BottomInterface` was never produced in production and the
    // bottom-interface tool could never be selected.
    let interface: Vec<(slicer_ir::ExtrusionPath3D, bool)> = collected
        .interface_paths
        .iter()
        .map(|(p, is_top)| convert_extrusion_path(p).map(|path| (path, *is_top)))
        .collect::<Result<_, _>>()?;
    let raft: Vec<_> = collected
        .raft_paths
        .iter()
        .map(convert_extrusion_path)
        .collect::<Result<_, _>>()?;

    let any_tagged = collected.support_path_origins.iter().any(Option::is_some)
        || collected.interface_path_origins.iter().any(Option::is_some)
        || collected.raft_path_origins.iter().any(Option::is_some);

    if !any_tagged {
        // F-28: previously this branch collapsed support + interface + raft into
        // ONE entry whose `role` fell through to `SupportRole::default()` ==
        // `SupportBody`, relabelling interface and raft paths as body and
        // discarding `is_top`.  Emit one entry per non-empty role bucket over
        // the same (empty) identity instead, so the untagged path carries the
        // same role fidelity as the tagged path below.
        let (interface_top, interface_bottom): (Vec<_>, Vec<_>) =
            interface.into_iter().partition(|(_, is_top)| *is_top);
        let buckets = [
            (slicer_ir::SupportRole::SupportBody, support),
            (
                slicer_ir::SupportRole::TopInterface,
                interface_top.into_iter().map(|(path, _)| path).collect(),
            ),
            (
                slicer_ir::SupportRole::BottomInterface,
                interface_bottom.into_iter().map(|(path, _)| path).collect(),
            ),
            (slicer_ir::SupportRole::Raft, raft),
        ];
        return Ok(slicer_ir::SupportIR {
            schema_version: slicer_ir::CURRENT_SUPPORT_IR_SCHEMA_VERSION,
            global_layer_index: layer_index,
            entries: buckets
                .into_iter()
                .filter(|(_, paths): &(_, Vec<slicer_ir::ExtrusionPath3D>)| !paths.is_empty())
                .map(|(role, paths)| slicer_ir::SupportEntry {
                    object_id: String::new(),
                    region_id: 0,
                    role,
                    paths,
                    ..Default::default()
                })
                .collect(),
        });
    }

    // In identity mode, use ONE shared bucket across all three collections so
    // that first-seen origin order is global (not per-collection).  Each region
    // accumulator holds three separate path vecs, one per collection.
    struct SupportRegion {
        object_id: String,
        region_id: u64,
        variant_chain: Vec<(String, slicer_ir::PaintValue)>,
        family_id: String,
        body_id: String,
        demand_ids: Vec<String>,
        support: Vec<slicer_ir::ExtrusionPath3D>,
        interface_top: Vec<slicer_ir::ExtrusionPath3D>,
        interface_bottom: Vec<slicer_ir::ExtrusionPath3D>,
        raft: Vec<slicer_ir::ExtrusionPath3D>,
    }

    fn mint_support_region(o: &OriginId) -> SupportRegion {
        SupportRegion {
            object_id: o.object_id.clone(),
            region_id: o.region_id,
            variant_chain: o.variant_chain.clone(),
            family_id: String::new(),
            body_id: String::new(),
            demand_ids: Vec::new(),
            support: Vec::new(),
            interface_top: Vec::new(),
            interface_bottom: Vec::new(),
            raft: Vec::new(),
        }
    }

    let mut bucket = OriginBucket::new(true, mint_support_region);

    bucket
        .drain(
            "support",
            support,
            &collected.support_path_origins,
            |r, p| r.support.push(p),
        )
        .map_err(|e| support_untagged_msg(e, "support"))?;

    bucket
        .drain(
            "interface",
            interface,
            &collected.interface_path_origins,
            |r, (path, is_top)| {
                if is_top {
                    r.interface_top.push(path)
                } else {
                    r.interface_bottom.push(path)
                }
            },
        )
        .map_err(|e| support_untagged_msg(e, "interface"))?;

    bucket
        .drain("raft", raft, &collected.raft_path_origins, |r, p| {
            r.raft.push(p)
        })
        .map_err(|e| support_untagged_msg(e, "raft"))?;

    let entries = bucket
        .into_regions()
        .into_iter()
        .flat_map(|r| {
            let mut identities: Vec<_> = plan
                .into_iter()
                .flat_map(|p| p.entries.iter())
                .filter(|e| {
                    e.global_layer_index == layer_index as i32
                        && e.object_id == r.object_id
                        && e.region_id == r.region_id
                        // The plan joins by FULL origin: a plan entry for a
                        // sibling chain of the same (object, region) is a
                        // different source identity and must not supply this
                        // region's family/body/demand attribution.
                        && e.variant_chain == r.variant_chain
                })
                .flat_map(|e| {
                    let body_ids = if e.body_ids.is_empty() {
                        vec![String::new()]
                    } else {
                        e.body_ids.clone()
                    };
                    body_ids
                        .into_iter()
                        .map(move |body_id| (e.family_id.clone(), body_id, e.demand_ids.clone()))
                })
                .collect();
            if identities.is_empty() {
                identities.push((r.family_id, r.body_id, r.demand_ids));
            }
            let roles = [
                (slicer_ir::SupportRole::SupportBody, r.support),
                (slicer_ir::SupportRole::TopInterface, r.interface_top),
                (slicer_ir::SupportRole::BottomInterface, r.interface_bottom),
                (slicer_ir::SupportRole::Raft, r.raft),
            ];
            identities
                .into_iter()
                .flat_map(move |(family_id, body_id, demand_ids)| {
                    roles
                        .iter()
                        .filter(|(_, paths)| !paths.is_empty())
                        .map({
                            let object_id = r.object_id.clone();
                            let variant_chain = r.variant_chain.clone();
                            move |(role, paths)| slicer_ir::SupportEntry {
                                family_id: family_id.clone(),
                                body_id: body_id.clone(),
                                demand_ids: demand_ids.clone(),
                                object_id: object_id.clone(),
                                region_id: r.region_id,
                                variant_chain: variant_chain.clone(),
                                role: *role,
                                paths: paths.clone(),
                            }
                        })
                        .collect::<Vec<_>>()
                })
        })
        .collect();

    Ok(slicer_ir::SupportIR {
        schema_version: slicer_ir::CURRENT_SUPPORT_IR_SCHEMA_VERSION,
        global_layer_index: layer_index,
        entries,
    })
}

/// Map a `MarshalError` to a human-readable string, preserving the old
/// untagged-push message for support (contract test checks for "active slice
/// source region" or "without an active").
fn support_untagged_msg(e: MarshalError, kind: &str) -> String {
    match e {
        MarshalError::UntaggedPayload { index, .. } => format!(
            "{kind} path[{index}] was emitted without an active slice source region; \
             guest must access a slice-region-view (object-id/region-id/polygons/\
             infill-areas/effective-layer-height/z/has-nonplanar/boundary-paint) \
             before pushing support output for identity-preserving commit"
        ),
        other => String::from(other),
    }
}

// ── convert_perimeter_output ─────────────────────────────────────────────

/// Convert collected perimeter output into a slicer-ir `PerimeterIR`.
///
/// All wall loop paths are validated for NaN/Inf and feature-flag cardinality.
///
/// Identity preservation: if any origin tag is `Some`, regions are grouped by
/// `(object_id, region_id)` in stable first-seen order via `OriginBucket`.
///
/// The rotated-vs-original wall selection logic is preserved: when
/// `rotated_wall_loops` is non-empty, those replace the original `wall_loops`
/// as the canonical geometry.
///
/// If no origin tags are recorded (legacy callers), all output is flattened
/// into one synthetic region for backward compatibility.
pub fn convert_perimeter_output(
    collected: &PerimeterOutputCollected,
    layer_index: u32,
) -> Result<slicer_ir::PerimeterIR, String> {
    // When seam-placer has rotated wall loops, those are the canonical geometry.
    let (walls, wall_origins): (Vec<slicer_ir::WallLoop>, Vec<Option<OriginId>>) =
        if !collected.rotated_wall_loops.is_empty() {
            let rotated: Vec<slicer_ir::WallLoop> = collected
                .rotated_wall_loops
                .iter()
                .map(convert_wall_loop)
                .collect::<Result<_, _>>()?;
            (rotated, collected.rotated_wall_loop_origins.clone())
        } else {
            let original: Vec<slicer_ir::WallLoop> = collected
                .wall_loops
                .iter()
                .map(convert_wall_loop)
                .collect::<Result<_, _>>()?;
            (original, collected.wall_loop_origins.clone())
        };

    let infill_areas_per_call: Vec<Vec<slicer_ir::ExPolygon>> = collected
        .infill_areas
        .iter()
        .map(|areas| wit_to_ir_expolygons(areas))
        .collect();

    let seam_candidates: Vec<slicer_ir::SeamCandidate> = collected
        .seam_candidates
        .iter()
        .enumerate()
        .map(|(i, (pos, score))| {
            if pos.x.is_nan()
                || pos.x.is_infinite()
                || pos.y.is_nan()
                || pos.y.is_infinite()
                || pos.z.is_nan()
                || pos.z.is_infinite()
            {
                Err(format!("seam_candidate[{i}] has NaN/Inf coordinate"))
            } else if score.is_nan() || score.is_infinite() {
                Err(format!("seam_candidate[{i}] has NaN/Inf score"))
            } else {
                Ok(slicer_ir::SeamCandidate {
                    position: slicer_ir::Point3WithWidth {
                        x: pos.x,
                        y: pos.y,
                        z: pos.z,
                        width: 0.0,
                        flow_factor: 1.0,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    },
                    score: *score,
                    reason: slicer_ir::SeamReason::Aligned,
                })
            }
        })
        .collect::<Result<Vec<_>, _>>()?;

    // Convert collected resolved_seam to IR type.
    let resolved_seam =
        collected
            .resolved_seam
            .as_ref()
            .map(|(pos, wall_index)| slicer_ir::SeamPosition {
                point: slicer_ir::Point3WithWidth {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    width: 0.0,
                    flow_factor: 1.0,
                    dist_to_top_mm: 0.0,
                    overhang_quartile: None,
                    overhang_distance_mm: None,
                },
                wall_index: *wall_index,
            });
    let resolved_seam_origin = collected.resolved_seam_origin.as_ref();

    let any_tagged = wall_origins.iter().any(Option::is_some)
        || collected.seam_candidate_origins.iter().any(Option::is_some)
        || collected.infill_areas_origins.iter().any(Option::is_some);

    fn mint_perimeter_region(o: &OriginId) -> slicer_ir::PerimeterRegion {
        slicer_ir::PerimeterRegion {
            variant_chain: o.variant_chain.clone(),
            object_id: o.object_id.clone(),
            region_id: o.region_id,
            walls: Vec::new(),
            infill_areas: Vec::new(),
            seam_candidates: Vec::new(),
            resolved_seam: None,
        }
    }

    let mut bucket = OriginBucket::new(any_tagged, mint_perimeter_region);

    // Drain walls.
    bucket
        .drain("wall_loops", walls, &wall_origins, |r, wl| r.walls.push(wl))
        .map_err(|e| perimeter_untagged_msg(e, "wall_loop"))?;

    // Drain seam candidates.
    bucket
        .drain(
            "seam_candidates",
            seam_candidates,
            &collected.seam_candidate_origins,
            |r, sc| r.seam_candidates.push(sc),
        )
        .map_err(|e| perimeter_untagged_msg(e, "seam_candidate"))?;

    // Infill areas: per-origin drain (one entry per set_infill_areas call,
    // each paired with its own origin tag). Mirrors the wall_loops drain above;
    // every distinct (object_id, region_id) the guest touched gets its own
    // PerimeterRegion with the infill areas it emitted. Pre-fix this was a
    // single-item drain, so every perimeters guest that called
    // set_infill_areas more than once per dispatch (the painted-slice /
    // multi-region case) silently lost every region except the LAST in
    // dispatch order.
    let any_infill = infill_areas_per_call.iter().any(|areas| !areas.is_empty());
    if any_infill {
        // Filter empty Vec<ExPolygon> entries but keep origin indices
        // aligned so the OriginBucket grouping matches the guest's
        // per-call origin tags.
        let mut payloads: Vec<Vec<slicer_ir::ExPolygon>> = Vec::new();
        let mut origins: Vec<Option<OriginId>> = Vec::new();
        for (areas, origin) in infill_areas_per_call
            .iter()
            .zip(collected.infill_areas_origins.iter())
        {
            if !areas.is_empty() {
                payloads.push(areas.clone());
                origins.push(origin.clone());
            }
        }
        bucket
            .drain("infill_areas", payloads, &origins, |r, areas| {
                r.infill_areas = areas
            })
            .map_err(|e| perimeter_untagged_msg(e, "infill_areas"))?;
    }

    // Resolved seam: inject directly if any bucket exists.
    if let Some(rs) = &resolved_seam {
        let Some(origin) = resolved_seam_origin else {
            return Err(
                "resolved_seam was emitted without an active perimeter source region".to_string(),
            );
        };
        let rs_origins: Vec<Option<OriginId>> = vec![Some(origin.clone())];
        bucket
            .drain("resolved_seam", vec![rs.clone()], &rs_origins, |r, seam| {
                r.resolved_seam = Some(seam)
            })
            .map_err(|_| {
                "resolved_seam was emitted without an active perimeter source region".to_string()
            })?;
    }

    Ok(slicer_ir::PerimeterIR {
        schema_version: slicer_ir::SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: layer_index,
        regions: bucket.into_regions(),
    })
}

/// Map a `MarshalError` to a human-readable string for perimeter converters.
/// Contract test checks for "active perimeter source region" or "without an active".
fn perimeter_untagged_msg(e: MarshalError, kind: &str) -> String {
    match e {
        MarshalError::UntaggedPayload { index, .. } => format!(
            "{kind}[{index}] was emitted without an active perimeter source region; \
             guest must access a perimeter-region-view before pushing wall loops"
        ),
        other => String::from(other),
    }
}

// ── merge_slice_postprocess_into ─────────────────────────────────────────

/// Merge collected slice-postprocess output into an existing `SliceIR`,
/// preserving per-region identity.
///
/// SlicePostProcess modifies already-sliced regions: `set_polygons(key, polys)`
/// replaces the polygon set of the region matching `key`, and `set_path_z`
/// adjusts a Z coordinate on a polygon contour point. Regions not mentioned by
/// the guest pass through unchanged. Unknown `RegionKey` values (no matching
/// existing region) are a contract violation and produce a structured diagnostic
/// rather than inventing a synthetic region or silently dropping the update.
///
/// If no existing `SliceIR` is staged (identity-mapping failure), an error is
/// returned so the caller can decide whether to synthesize a fresh IR or fail.
pub fn merge_slice_postprocess_into(
    mut existing: slicer_ir::SliceIR,
    collected: &SlicePostprocessCollected,
) -> Result<slicer_ir::SliceIR, String> {
    for (i, (_, _, _, z)) in collected.path_z_updates.iter().enumerate() {
        if z.is_nan() || z.is_infinite() {
            return Err(format!("path_z_update[{i}] has NaN/Inf Z value ({z})"));
        }
    }

    let find_region = |regions: &[slicer_ir::SlicedRegion], key: &RegionKey| -> Option<usize> {
        let rid = key.region_id.parse::<u64>().ok()?;
        // Full source identity `(object_id, region_id, ordered variant_chain)`:
        // the WIT `region-key` carries the chain, and a pair-only match would
        // fold a paint-minted variant onto a chain sibling's slice region.
        // The chain is compared exactly — never sorted or normalized — and an
        // empty chain is a real value that only matches an empty chain.
        let chain = key
            .variant_chain
            .iter()
            .map(|(semantic, value)| (semantic.clone(), convert_paint_value(value)))
            .collect::<Vec<(String, slicer_ir::PaintValue)>>();
        regions.iter().position(|r| {
            r.object_id == key.object_id && r.region_id == rid && r.variant_chain == chain
        })
    };

    for (i, (key, polys)) in collected.polygon_updates.iter().enumerate() {
        let idx = find_region(&existing.regions, key).ok_or_else(|| {
            format!(
                "slice_postprocess polygon_update[{i}] targets unknown region \
             (object_id='{}', region_id='{}'); guest must reference an existing \
             slice-region-view identity for identity-preserving commit",
                key.object_id, key.region_id,
            )
        })?;
        existing.regions[idx].polygons = wit_to_ir_expolygons(polys);
    }

    for (i, (key, path_idx, vertex_idx, z)) in collected.path_z_updates.iter().enumerate() {
        let ridx = find_region(&existing.regions, key).ok_or_else(|| {
            format!(
                "slice_postprocess path_z_update[{i}] targets unknown region \
             (object_id='{}', region_id='{}')",
                key.object_id, key.region_id,
            )
        })?;
        let region = &mut existing.regions[ridx];
        let poly_count = region.polygons.len();
        let poly = region.polygons.get_mut(*path_idx as usize).ok_or_else(|| {
            format!(
                "slice_postprocess path_z_update[{i}]: polygon index {path_idx} out of range \
             for region ({}, {}) with {poly_count} polygons",
                key.object_id, key.region_id,
            )
        })?;
        // Z updates apply to contour points; validate vertex index bound.
        if (*vertex_idx as usize) >= poly.contour.points.len() {
            return Err(format!(
                "slice_postprocess path_z_update[{i}]: vertex index {vertex_idx} out of range \
                 for contour with {} points",
                poly.contour.points.len(),
            ));
        }
        // Z lives in ExPolygon contour — the IR expresses 2D contour points
        // only; path-Z updates are retained per-region as an attribute-less
        // no-op here since slicer_ir::ExPolygon has no per-point Z. Keeping
        // validation above guarantees the contract without mutating flat geometry.
        let _ = z;
    }

    Ok(existing)
}

// ── collect_postpass_output ──────────────────────────────────────────────

/// Collect and convert gcode commands from postpass output.
///
/// Returns `None` if no commands were emitted. Returns an error if any
/// unsupported command variant (e.g. `ZHop`) is present in the output.
pub fn collect_postpass_output(
    commands: &[GcodeCommandCollected],
) -> Result<Option<Vec<GCodeCommand>>, String> {
    if commands.is_empty() {
        return Ok(None);
    }

    let mut collected = Vec::with_capacity(commands.len());
    for (index, command) in commands.iter().enumerate() {
        let converted = match command {
            GcodeCommandCollected::Move(cmd) => GCodeCommand::Move {
                x: cmd.x,
                y: cmd.y,
                z: cmd.z,
                e: cmd.e,
                f: cmd.f,
                role: convert_extrusion_role(&cmd.role),
            },
            GcodeCommandCollected::Retract {
                length,
                speed,
                mode,
            } => GCodeCommand::Retract {
                length: *length,
                speed: *speed,
                mode: *mode,
            },
            GcodeCommandCollected::Unretract {
                length,
                speed,
                mode,
            } => GCodeCommand::Unretract {
                length: *length,
                speed: *speed,
                mode: *mode,
            },
            GcodeCommandCollected::FanSpeed(value) => GCodeCommand::FanSpeed { value: *value },
            GcodeCommandCollected::Temperature {
                tool,
                celsius,
                wait,
            } => GCodeCommand::Temperature {
                tool: *tool,
                celsius: *celsius,
                wait: *wait,
            },
            GcodeCommandCollected::ToolChange {
                after_entity_index,
                from_tool,
                to_tool,
            } => GCodeCommand::ToolChange {
                after_entity_index: *after_entity_index,
                from: *from_tool,
                to: *to_tool,
            },
            GcodeCommandCollected::Comment(text) => GCodeCommand::Comment { text: text.clone() },
            GcodeCommandCollected::Raw(text) => GCodeCommand::Raw { text: text.clone() },
            GcodeCommandCollected::ZHop { .. } => {
                return Err(format!(
                    "postpass gcode output command {index} used push-z-hop, but GCodeIR has no z-hop command variant"
                ));
            }
        };
        collected.push(converted);
    }

    Ok(Some(collected))
}

// ── Prepass slice-postprocess harvest (packet 60, D2/D6) ─────────────────────

/// Lift one WIT `region-key` from `slice-postprocess-output` into the exact IR
/// region identity.
fn slice_postprocess_key_to_ir(
    key: &crate::host::prepass_slice_postprocess::RegionKey,
) -> Result<slicer_ir::RegionKey, String> {
    let region_id = crate::host::parse_canonical_region_id(&key.region_id).map_err(|reason| {
        format!(
            "slice-postprocess-output: region '{}'/'{}' has invalid identity: invalid region-id: {reason}",
            key.object_id, key.region_id
        )
    })?;
    Ok(slicer_ir::RegionKey {
        global_layer_index: key.global_layer_index,
        object_id: key.object_id.clone(),
        region_id,
        variant_chain: key
            .variant_chain
            .iter()
            .map(|(semantic, value)| (semantic.clone(), convert_paint_value(value)))
            .collect(),
    })
}

/// Pure core of the `PrePass::SliceTransform` / `PrePass::SlicePostProcess`
/// harvest: the guest's `set-*` calls, in call order, become
/// [`slicer_core::PrepassStageOutput::SlicePostProcess`]. No geometry or index
/// validation against `SliceIR` happens here; the commit owns that.
#[allow(clippy::type_complexity)]
pub fn harvest_prepass_slice_postprocess_from(
    polygon_updates: Vec<(
        crate::host::prepass_slice_postprocess::RegionKey,
        Vec<crate::host::ExPolygon>,
    )>,
    uncompensated_updates: Vec<(
        crate::host::prepass_slice_postprocess::RegionKey,
        Vec<crate::host::ExPolygon>,
    )>,
    path_z_updates: Vec<crate::host::prepass_slice_postprocess::PathZUpdate>,
) -> Result<slicer_core::PrepassStageOutput, String> {
    let lift = |updates: Vec<(
        crate::host::prepass_slice_postprocess::RegionKey,
        Vec<crate::host::ExPolygon>,
    )>|
     -> Result<Vec<(slicer_ir::RegionKey, Vec<slicer_ir::ExPolygon>)>, String> {
        updates
            .iter()
            .map(|(key, polygons)| {
                Ok((
                    slice_postprocess_key_to_ir(key)?,
                    wit_to_ir_expolygons(polygons),
                ))
            })
            .collect()
    };
    Ok(slicer_core::PrepassStageOutput::SlicePostProcess {
        polygon_updates: lift(polygon_updates)?,
        uncompensated_updates: lift(uncompensated_updates)?,
        path_z_updates: path_z_updates
            .iter()
            .map(|update| {
                Ok(slicer_core::SlicePathZUpdate {
                    key: slice_postprocess_key_to_ir(&update.key)?,
                    path_index: update.path_index,
                    vertex_index: update.vertex_index,
                    z: update.z,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
    })
}
