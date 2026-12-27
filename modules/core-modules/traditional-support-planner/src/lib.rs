// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Support/SupportMaterial.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Traditional support planner.
//!
//! Plans cross-layer contact, base, interface, obstacle, and termination
//! geometry for traditional support, emitting `SupportPlanIR` inside
//! `PrePass::SupportGeometry`.
//!
//! The planner consumes strategy-neutral host analysis (`SupportAnalysisView`)
//! and emits universal structural `SupportPlanIR` v2.0.0 entries: stable
//! `family_id = "traditional"`, demand/body IDs, contact-area body/interface
//! roles derived across layers, and anchored plate/model termination. It never
//! emits nozzle-width toolpaths — the `traditional-support` renderer scan-fills
//! only the planned body/interface polygons.

#![warn(missing_docs)]
#![warn(unused_imports)]

pub mod agg_raster;

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

use std::collections::btree_map;
use std::collections::{BTreeMap, BTreeSet};

use slicer_core::flow::line_width_to_spacing;
use slicer_ir::SupportPlanDeclineReason;
use slicer_sdk::prelude::*;

/// Canonical `SupportGridPattern::island_samples` shrinks each expolygon by
/// `offset(expoly, -20)` orca nm before sampling it. 20 orca nm is 0.2 PnP
/// units, which truncates to 0; rounded AWAY from zero to one whole unit
/// (`-0.0001` mm) so the inset stays a real shrink.
const ISLAND_SAMPLE_INSET_MM: f32 = -0.0001;
/// Canonical `expansion_to_propagate` is `-3` orca nm = -0.03 PnP units, which
/// truncates to 0 on `i64`. Rounded AWAY from zero to `-1`: the propagated area
/// must stay strictly smaller than the printed one, and rounding to 0 would
/// delete that semantic outright.
const OFFSET_TO_PROPAGATE: i64 = -1;
/// Canonical `expansion_to_slice` is `scaled_spacing / 2 + 5` orca nm on the
/// support extrusion flow. The `+5` is 0.05 PnP units, rounded UP to `1` (the
/// conservative direction: the printed area may never under-cover). The agg
/// arm feeds the base from `support_flow_spacing_mm` -- the resolved support
/// flow spacing from `from_config` -- matching canonical's input.
const OFFSET_TO_SLICE_EPSILON: i64 = 1;

/// Which area-propagation path the traditional planner uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterizerMode {
    /// Canonical `SupportGridPattern` AGG rasterization. **Opt-in**: a faithful
    /// port block-snaps the carry (canonical `seed_fill_block`,
    /// `SupportMaterial.cpp`), which PnP's demand model cannot absorb. See
    /// DEV-166.
    Agg,
    /// The pre-241 propagate-without-growth semantic. **This is the default.**
    LegacySemantic,
}

/// Multi-layer traditional support planner.
#[allow(dead_code)]
pub struct SupportPlanner {
    enabled: bool,
    /// Canonical support family selected for the matching renderer.
    support_family: String,
    /// Number of dense interface layers at the top of each support column.
    support_interface_top_layers: i32,
    /// Number of dense interface layers at the bottom of each support column.
    /// Automatic values are expanded by the host before this guest sees config.
    support_interface_bottom_layers: i32,
    /// Distance in mm from column tops to add intermediate model layers.
    /// Orca key `support_top_z_distance`.
    support_top_z_distance: f32,
    /// Support layer height in mm (0.0 = use model layer height).
    support_layer_height_mm: f32,
    /// Packet 239c: support rows may leave the object layer grid. When true,
    /// canonical `bottom_contact_layer` (enabled branch) plus
    /// `generate_support_layers` let intermediate support rows print between
    /// object planes; when false, `anchor_z` stays a grid-exact copy of the
    /// object plane (canonical `sync_gap_with_object_layer`).
    independent_support_layer_height: bool,
    /// XY clearance in mm held between support and the object during base-layer
    /// trimming, mirroring canonical `SupportParameters::gap_xy`.
    support_object_xy_distance: f32,
    /// `support_object_first_layer_gap` (`gap_xy_first_layer` in canonical):
    /// the object-layer-0 occupancy clearance, substituted for
    /// `support_object_xy_distance` on the object's first layer only.
    support_object_first_layer_gap: f32,
    /// `support_bottom_z_distance` (`gap_object_support` in canonical): the Z
    /// gap held between a model-termination surface and the lowest support
    /// layer above it.
    support_bottom_z_distance: f32,
    /// Object layer height in mm, used to snap `support_bottom_z_distance` to
    /// whole object layers when `independent_support_layer_height` is false.
    layer_height_mm: f32,
    /// Extrusion line width in mm. Canonical expands the bottom contact area by
    /// one support-flow width (`bottom_contact_layers_and_layer_support_areas`).
    line_width_mm: f32,
    /// Support extrusion flow spacing in mm: canonical
    /// `SupportParameters::support_material_flow` (`Flow.cpp`) resolved through
    /// `slicer_core::flow::line_width_to_spacing` (OrcaSlicer
    /// `Flow::rounded_rectangle_extrusion_spacing`). The object-constant flow
    /// spacing, not a per-layer quantity.
    support_flow_spacing_mm: f32,
    /// Support base pattern spacing in mm. Canonical `SupportGridPattern`
    /// derives `grid_resolution` from this base plus the resolved support-flow
    /// spacing, and derives its extrusion width from that flow spacing.
    support_base_pattern_spacing_mm: f32,
    /// Packet 241: which area-propagation path to run. `LegacySemantic` (the
    /// default) keeps the pre-241 propagate-without-growth behaviour; `Agg`
    /// opts in to the canonical `SupportGridPattern` rasterization and its
    /// DEV-166 block-snapping divergence.
    pub support_area_rasterizer: RasterizerMode,
    /// Belt-printer floor plane in the slicing frame (`None` in Cartesian mode).
    belt_floor: Option<slicer_sdk::belt_floor::BeltFloor>,
}

#[slicer_module]
impl PrepassModule for SupportPlanner {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Every key read below is declared in this module's manifest with a
        // registry default, so an always-resolved view holds all of them; a
        // missing or wrong-typed value is a config defect, not a fallback.
        let enabled = config.require_bool("enable_support")?;
        let support_family = canonical_support_family(config);
        let support_interface_top_layers =
            config.require_int("support_interface_top_layers")? as i32;
        // Automatic values are expanded by the host before this guest sees
        // config (packet 4), so the delivered value is already concrete.
        let support_interface_bottom_layers =
            config.require_int("support_interface_bottom_layers")? as i32;
        let support_top_z_distance = config.require_float("support_top_z_distance")? as f32;
        // `0.0` is the sentinel for "same as the model layer height" (see the
        // manifest declaration), so the zero value must flow through.
        let support_layer_height_mm = config.require_float("support_layer_height_mm")? as f32;
        // Packet 239c: default true, matching the manifest declaration and
        // canonical `PrintConfig.cpp` `init_fff_params` (coBool, default
        // true). When true, `plan_candidate` derives free-floating
        // intermediate support planes; when false the plan is byte-identical
        // to the pre-239c grid-exact behavior. Required read (packet 06,
        // AC-3): the key is declared `bool` in the manifest with a seeded
        // `true` default, so a bound view always holds it and the previous
        // `.unwrap_or(true)` fallback becomes a hard requirement.
        let independent_support_layer_height =
            config.require_bool("independent_support_layer_height")?;
        // `support_overhang_angle` is no longer read here. Contact detection
        // moved to `PrePass::SupportAnalysis`, which consumes that key from the
        // resolved config and hands this planner finished contacts.
        let support_object_xy_distance = config.require_float("support_object_xy_distance")? as f32;
        // Host-declared support keys (no module default in the manifest; the
        // host registry seeds canonical's 0.2 mm defaults).
        let support_object_first_layer_gap =
            config.require_float("support_object_first_layer_gap")? as f32;
        let support_bottom_z_distance = config.require_float("support_bottom_z_distance")? as f32;
        let line_width_mm = config.require_float("line_width")? as f32;
        // Packet 05 (MX-003): the support extrusion flow's own width inputs.
        // `nozzle_diameter` and `layer_height` are required reads (declared in
        // this module's manifest with seeded defaults); `support_line_width`
        // resolves through `require_abs_value` against the nozzle base.
        // `layer_height` is the object's declared layer height -- not
        // `support_layer_height_mm` (the 0.0 same-as-model sentinel) and not
        // the per-layer `LayerPlanViewEntry::effective_layer_height`.
        let nozzle_diameter = config.require_float("nozzle_diameter")?;
        let layer_height_mm = config.require_float("layer_height")? as f32;
        let resolved_support_line_width =
            config.require_abs_value("support_line_width", nozzle_diameter)? as f32;
        // Canonical auto rule (canonical `Flow::support_material_flow`,
        // `Flow.cpp`), applied verbatim from `TreeSupport::from_config`
        // (`modules/core-modules/tree-support/src/lib.rs`): a non-positive
        // `support_line_width` falls back to `line_width`, a non-positive
        // `line_width` (Orca's auto `0`) to the nozzle diameter, and a
        // non-positive nozzle to the `0.4` literal -- all four arms, so a
        // `nozzle_diameter = 0.0` config with a non-positive `line_width`
        // still lands on canonical's nozzle-default width instead of 0.0,
        // which `line_width_to_spacing` would reject.
        let line_width_fallback = match config.get("line_width") {
            Some(ConfigValue::Float(w)) if *w > 0.0 => *w as f32,
            _ if nozzle_diameter > 0.0 => nozzle_diameter as f32,
            _ => 0.4,
        };
        let support_line_width_mm = if resolved_support_line_width > 0.0 {
            resolved_support_line_width
        } else {
            line_width_fallback
        };
        // `line_width_to_spacing` rejects a non-positive spacing
        // (`NegativeSpacingError`); the `unwrap_or` fallback follows the
        // `GyroidInfill::run_infill` bridging-arm precedent
        // (`modules/core-modules/gyroid-infill/src/lib.rs`) and keeps the flow
        // spacing -- and therefore the agg arm's `offset_to_slice` derivation
        // (packet 05 step 3) -- non-negative across the declared
        // `support_line_width` `min = 0.0` range instead of panicking or
        // inverting.
        let support_flow_spacing_mm = line_width_to_spacing(support_line_width_mm, layer_height_mm)
            .unwrap_or(support_line_width_mm);
        let support_base_pattern_spacing_mm =
            config.require_float("support_base_pattern_spacing")? as f32;
        // A present-but-unknown string is fatal; a missing or wrong-typed value
        // falls back to `legacy_semantic` (the `SeamPlacer` precedent). `agg` is
        // opt-in: see DEV-166 and the manifest comment on this key.
        let support_area_rasterizer = match config.get("support_area_rasterizer") {
            Some(ConfigValue::String(s)) => match s.as_str() {
                "agg" => RasterizerMode::Agg,
                "legacy_semantic" => RasterizerMode::LegacySemantic,
                other => {
                    return Err(ModuleError::fatal(
                        1,
                        format!(
                            "unknown support_area_rasterizer: {other};                              allowed values: agg, legacy_semantic"
                        ),
                    ));
                }
            },
            _ => RasterizerMode::LegacySemantic,
        };
        let belt_floor = slicer_sdk::belt_floor::BeltFloor::from_config(config)?;
        Ok(Self {
            enabled,
            support_family,
            support_interface_top_layers,
            support_interface_bottom_layers,
            support_top_z_distance,
            support_layer_height_mm,
            independent_support_layer_height,
            support_object_xy_distance,
            support_object_first_layer_gap,
            support_bottom_z_distance,
            layer_height_mm,
            line_width_mm,
            support_flow_spacing_mm,
            support_base_pattern_spacing_mm,
            support_area_rasterizer,
            belt_floor,
        })
    }

    fn run_support_geometry(
        &self,
        objects: &[MeshObjectView],
        layer_plan: &LayerPlanView,
        region_segmentation: &RegionSegmentationView,
        support_geometry: &SupportGeometryView,
        output: &mut SupportGeometryOutput,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        self.run_support_geometry_with_analysis(
            objects,
            layer_plan,
            region_segmentation,
            &SupportAnalysisView::default(),
            support_geometry,
            output,
            config,
        )
    }

    fn run_support_geometry_with_analysis(
        &self,
        objects: &[MeshObjectView],
        layer_plan: &LayerPlanView,
        _region_segmentation: &RegionSegmentationView,
        support_analysis: &SupportAnalysisView,
        _support_geometry: &SupportGeometryView,
        output: &mut SupportGeometryOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.enabled {
            for obj in objects {
                for candidate in support_analysis
                    .candidates
                    .iter()
                    .filter(|candidate| candidate.object_id == obj.object_id)
                {
                    if candidate_family(candidate, support_analysis).as_deref()
                        == Some("traditional")
                    {
                        push_policy_declined(output, obj, candidate)?;
                    }
                }
            }
            return Ok(());
        }

        if layer_plan.layers.is_empty() {
            return Err(ModuleError::fatal(1, "empty layer-plan-view"));
        }

        for obj in objects {
            self.plan_for_object(obj, layer_plan, support_analysis, output)?;
        }

        Ok(())
    }
}

impl SupportPlanner {
    fn plan_for_object(
        &self,
        obj: &MeshObjectView,
        layer_plan: &LayerPlanView,
        support_analysis: &SupportAnalysisView,
        output: &mut SupportGeometryOutput,
    ) -> Result<(), ModuleError> {
        let num_layers = layer_plan.layers.len() as u32;
        if num_layers == 0 {
            return Ok(());
        }

        // Intermediate planes need identities distinct from their bracketing
        // grid rows. Reuse an identity when candidates declare the same plane
        // so same-family aggregation can still union their geometry.
        let mut intermediate_plane_indices = BTreeMap::<i64, i32>::new();
        let mut pending_entries = Vec::new();

        for candidate in support_analysis
            .candidates
            .iter()
            .filter(|candidate| candidate.object_id == obj.object_id)
        {
            if candidate_family(candidate, support_analysis).as_deref() != Some("traditional") {
                continue;
            }
            self.plan_candidate(
                obj,
                layer_plan,
                support_analysis,
                candidate,
                &mut pending_entries,
                output,
            )?;
        }

        let mut emitted =
            if self.independent_support_layer_height && self.support_layer_height_mm > 0.0 {
                let mut coarse = Vec::new();
                self.emit_coarse_entries(
                    layer_plan,
                    &mut pending_entries,
                    &mut intermediate_plane_indices,
                    &mut coarse,
                )?;
                coarse
            } else {
                std::mem::take(&mut pending_entries)
            };
        // One entry per support-region identity is the producer's contract,
        // not the host's to repair. See `merge_region_identity_entries`.
        // 240a deliberately leaves raft and model Z values overlapping while
        // the layer plan keeps their positive-band indices distinct. Preserve
        // both grid rows in that one case; the public merge helper remains
        // strict for producer fixtures and synthesized off-grid identities.
        merge_region_identity_entries_with_layer_plan(&mut emitted, layer_plan)?;
        for entry in emitted {
            output
                .push_support_plan_entry(entry)
                .map_err(|e| ModuleError::fatal(1, format!("push_support_plan failed: {e}")))?;
        }

        Ok(())
    }

    /// Ticket 19 territory clip: keep geometry on the side of a modifier
    /// boundary this family owns. A minted sub-region keeps `polys ∩ own`; a
    /// base region keeps `polys - inflate(foreign, line width)` so the two
    /// families never touch. Orca has no per-region support family; this has
    /// no canonical counterpart.
    fn clip_to_territory(
        &self,
        polys: Vec<ExPolygon>,
        support_analysis: &SupportAnalysisView,
        object_id: &str,
        region_id: &str,
        variant_chain: &[(String, PaintValue)],
        layer: u32,
    ) -> Vec<ExPolygon> {
        if polys.is_empty() {
            return polys;
        }
        if let Some(own) =
            support_analysis.region_territory(object_id, layer, region_id, variant_chain)
        {
            return host::clip_polygons(&polys, own, ClipOperation::Intersection);
        }
        let Some(partition) = support_analysis.territory_partition(object_id, layer, "traditional")
        else {
            return polys;
        };
        if partition.foreign.is_empty() {
            return polys;
        }
        let bar = if self.line_width_mm > 0.0 {
            let grown = host::offset_polygons(
                &partition.foreign,
                self.line_width_mm,
                OffsetJoinType::Miter,
                0.0,
            );
            if grown.is_empty() {
                partition.foreign
            } else {
                grown
            }
        } else {
            partition.foreign
        };
        host::clip_polygons(&polys, &bar, ClipOperation::Difference)
    }

    fn plan_candidate(
        &self,
        obj: &MeshObjectView,
        layer_plan: &LayerPlanView,
        support_analysis: &SupportAnalysisView,
        candidate: &SupportAnalysisCandidate,
        pending_entries: &mut Vec<SupportPlanEntry>,
        output: &mut SupportGeometryOutput,
    ) -> Result<(), ModuleError> {
        let demand_id = format!("demand-{}", candidate.id);
        let body_id = format!("traditional-body-{}-{}", obj.object_id, candidate.id);

        // Packet 08 (M-02): second line of defence against the `num_layers - 1`
        // underflow below. `plan_for_object` already early-returns on an empty
        // plan; this guard gives `plan_candidate` its own, declining the
        // candidate instead of underflowing `0 - 1`. `plan_for_object`'s guard
        // stays untouched — this is the second line of defence, not a
        // replacement.
        let Some(last_layer) = layer_plan.layers.len().checked_sub(1) else {
            return push_declined(
                output,
                obj,
                candidate,
                demand_id,
                SupportPlanDeclineReason::NoRoute,
            );
        };

        if candidate.blocked {
            return push_declined(
                output,
                obj,
                candidate,
                demand_id,
                SupportPlanDeclineReason::Blocked,
            );
        }

        let candidate_geometry: Vec<ExPolygon> = candidate
            .geometry
            .iter()
            .filter(|polygon| polygon.contour.points.len() >= 3)
            .cloned()
            .collect();
        if candidate_geometry.is_empty() {
            return push_declined(
                output,
                obj,
                candidate,
                demand_id,
                SupportPlanDeclineReason::NoRoute,
            );
        }

        let contact_layer = candidate.global_layer_index.min(last_layer as u32);

        // The candidate *is* the contact. `PrePass::SupportAnalysis` derives it
        // with canonical `detect_overhangs` semantics — the angle-thresholded
        // 2D difference between this layer's slice and the grown layer below —
        // so there is nothing further to detect here.
        //
        // This planner previously re-derived contact geometry from downward-
        // facing mesh facets, filtered by whether each facet's Z span crossed
        // this layer's slab. That was wrong twice over: canonical contact
        // detection is 2D over slices rather than 3D over facets, and a step
        // overhang (whose facets are coplanar) crosses at most one slab, so
        // every other candidate was declined `NoRoute`. On the decisive
        // SupportTest fixture that rejected 150 of 150 candidates.
        //
        // Do not reintroduce a second overhang algorithm here. If contact
        // geometry looks wrong, fix `detect_support_overhangs`, which both
        // families share.
        let contact_geometry = candidate_geometry.clone();

        let model_layer_height = layer_plan.layers[contact_layer as usize].effective_layer_height;

        // The candidate's layer is the first layer that *contains* the
        // overhang, so the overhanging surface sits at the bottom of that
        // layer — i.e. at the top of the layer below it. Support must stop
        // `support_top_z_distance` below that plane.
        //
        // The gap is measured by walking actual layer Z rather than dividing by
        // `effective_layer_height`: that field is derived per global layer from
        // object participation and is not a dependable per-layer thickness in
        // the guest view. Dividing by it yielded an offset of zero here (so
        // support fused to the model) and tens of layers in the tree planner.
        let overhang_plane_z = layer_plan.layers[contact_layer.saturating_sub(1) as usize].z;
        let target_top_z = overhang_plane_z - self.support_top_z_distance;
        let mut emit_top_layer = contact_layer.saturating_sub(1);
        while emit_top_layer > 0 && layer_plan.layers[emit_top_layer as usize].z > target_top_z {
            emit_top_layer -= 1;
        }

        // Prefer the highest eligible model termination reached during descent.
        // An empty analysis list preserves the plate fallback contract.
        let model_termination_layer = support_analysis
            .termination_surfaces
            .iter()
            .filter(|surface| {
                surface.object_id == obj.object_id
                    && surface.region_id == candidate.region_id
                    && surface.variant_chain == candidate.variant_chain
                    && surface.global_support_layer_index < emit_top_layer
                    && expolygons_overlap(&contact_geometry, &surface.polygons)
            })
            .map(|surface| surface.global_support_layer_index)
            .max();
        // `None` means the column runs to the build plate. The plate is not a
        // model surface, so it carries no bottom interface and no bottom Z gap:
        // there is nothing beneath to interface with.
        //
        // `Some(surface_layer)` terminates on the model: canonical
        // `SlicingParameters::create_from_config` snaps `gap_object_support`
        // (`support_bottom_z_distance`) to a whole number of object layers
        // when `independent_support_layer_height` is false, and
        // `trim_support_layers_by_object` holds that gap above the model
        // surface. Advance the lowest emitted support layer to the first
        // support layer whose z is at least `surface_z + snapped_gap`.
        let snapped_bottom_gap = if self.independent_support_layer_height {
            self.support_bottom_z_distance
        } else if self.layer_height_mm > 0.0 {
            (self.support_bottom_z_distance / self.layer_height_mm).round() * self.layer_height_mm
        } else {
            self.support_bottom_z_distance
        };
        let termination_layer = match model_termination_layer {
            None => 0,
            Some(surface_layer) => {
                let surface_z = layer_plan
                    .layers
                    .get(surface_layer as usize)
                    .map_or(0.0, |layer| layer.z);
                let target_z_units = mm_to_units(surface_z + snapped_bottom_gap);
                layer_plan
                    .layers
                    .iter()
                    .position(|layer| mm_to_units(layer.z) >= target_z_units)
                    .map_or(emit_top_layer.saturating_add(1), |position| position as u32)
            }
        };

        // Occupancy rejection is handled by the propagation carry below, which
        // subtracts the object (plus `support_object_xy_distance` clearance)
        // from the carried area layer by layer. A separate pre-pass used to
        // reject the whole body on any overlap and `return Ok(())` — a silent
        // drop that recorded a diagnostic but no declined entry, so the demand
        // vanished from `SupportPlanIR` with nothing marking it unmet. It also
        // rejected on mere overlap rather than shrinking the body around the
        // obstacle, which is what canonical's per-layer `diff` does.

        let top_layers = self.support_interface_top_layers.max(0) as u32;
        let bottom_layers = self.support_interface_bottom_layers.max(0) as u32;
        // G-18: widen the traditional top band only for a raw positive bottom count;
        // see design.md §Plan Corrections item 4.
        let top_interface_layers =
            top_layers + u32::from(self.support_interface_bottom_layers >= 1);

        // Canonical downward propagation (`generate_base_layers` /
        // `bottom_contact_layers_and_layer_support_areas`). Two properties
        // matter and both were missing before packet 224, when this loop emitted
        // the unmodified contact polygon at every layer:
        //
        // 1. **The carry does not grow.** Canonical propagates a *smaller* area
        //    than it prints (`extract_support(expansion_to_propagate)` versus
        //    `(expansion_to_slice)`) precisely so base areas do not swell with
        //    depth.
        //
        //    Packet 241 supplies the missing half. `RasterizerMode::Agg`
        //    (opt-in) routes both areas through the ported
        //    `SupportGridPattern` port in `agg_raster`, so the printed area
        //    really is the grid-snapped `expansion_to_slice` extraction and the
        //    carry really is the smaller `expansion_to_propagate` one.
        //    `RasterizerMode::LegacySemantic` -- propagate the trimmed contact
        //    area unexpanded, print the same thing -- is the DEFAULT, because
        //    canonical `seed_fill_block` block-snapping grows the carry by one
        //    macro-block extent that PnP's demand model cannot absorb
        //    (DEV-166). This closes gap-register row G-07.
        //
        // 2. **Each layer is trimmed against the object.** Canonical trims in
        //    `trim_support_layers_by_object` using `gap_xy`
        //    (`support_object_xy_distance`), holding a real XY clearance rather
        //    than merely avoiding overlap.
        //
        // The carry is stateful across layers, so it is built top-down here and
        // consumed by the emit loop below.
        let mut propagated_by_layer: BTreeMap<u32, Vec<ExPolygon>> = BTreeMap::new();
        let mut carry = contact_geometry.clone();
        // Every emitted layer is trimmed against the exact per-layer model
        // occupancy. The contact geometry is an analysis input, not a license
        // for the renderer to overlap the model at the chosen support Z.
        let trim_end = emit_top_layer + 1;
        // The per-layer trimming mask: model occupancy inflated by `gap_xy`.
        // Canonical feeds exactly this set both to the layer trim and to
        // `SupportGridPattern`'s trimming polygons, so it is computed once and
        // shared. An empty mask stays empty rather than being handed to the
        // clipper, so a difference against nothing can never empty the carry.
        let mut blocked_at: Option<u32> = None;
        for layer in (termination_layer..trim_end).rev() {
            if let Some(belt_floor) = self.belt_floor {
                let z = layer_plan.layers[layer as usize].z;
                carry = belt_floor.clip_polygons_above_floor(&carry, z);
                if carry.is_empty() {
                    // Column has landed cleanly on the belt floor.
                    break;
                }
            }
            let occupancy = occupancy_at(
                support_analysis,
                &obj.object_id,
                &candidate.region_id,
                &candidate.variant_chain,
                layer,
            );
            // On the object's own first layer canonical substitutes
            // `support_object_first_layer_gap` for `support_object_xy_distance`;
            // all other layers keep the plain object XY clearance.
            let clearance_mm = if layer == 0 {
                self.support_object_first_layer_gap
            } else {
                self.support_object_xy_distance
            };
            let trimming: Vec<ExPolygon> = if occupancy.is_empty() {
                Vec::new()
            } else if clearance_mm > 0.0 {
                let clearance =
                    host::offset_polygons(&occupancy, clearance_mm, OffsetJoinType::Miter, 0.0);
                if clearance.is_empty() {
                    occupancy
                } else {
                    clearance
                }
            } else {
                occupancy
            };
            if !trimming.is_empty() {
                carry = host::clip_polygons(&carry, &trimming, ClipOperation::Difference);
            }
            // Ticket 19: keep the column on the side of a modifier boundary
            // this family owns. See `clip_to_territory`.
            carry = self.clip_to_territory(
                carry,
                support_analysis,
                &obj.object_id,
                &candidate.region_id,
                &candidate.variant_chain,
                layer,
            );
            if carry.is_empty() {
                blocked_at = Some(layer);
                break;
            }
            // Printed area vs propagated area. The two rasterizer modes differ
            // HERE and nowhere else in this loop.
            let printed = match self.support_area_rasterizer {
                // Pre-241 semantic, unchanged: print and propagate the same
                // trimmed carry.
                RasterizerMode::LegacySemantic => carry.clone(),
                // Canonical `SupportGridPattern`: one grid per layer, built from
                // the carry and the same inflated-occupancy trimming mask, then
                // extracted twice at two different in-cell expansions.
                RasterizerMode::Agg => {
                    let grid = agg_raster::SupportGrid::new(
                        &carry,
                        &trimming,
                        self.support_base_pattern_spacing_mm,
                        self.support_flow_spacing_mm,
                    );
                    // Both offsets are clamped into the in-cell bound first, so
                    // the `Err` arm is unreachable here; it is mapped to a
                    // fatal `ModuleError` with the error's Display text rather
                    // than unwrapped, because `extract_islands` now reports the
                    // violation as a typed error instead of asserting (packet
                    // 08, MX-020).
                    let max_offset = agg_raster::max_in_cell_offset(grid.params().pixel_size);
                    let offset_to_slice = (mm_to_units(self.support_flow_spacing_mm) / 2
                        + OFFSET_TO_SLICE_EPSILON)
                        .clamp(0, max_offset);
                    let offset_to_propagate = OFFSET_TO_PROPAGATE.clamp(-max_offset, 0);

                    // Expanding extraction: canonical samples the union of the
                    // support polygons themselves.
                    let slice_islands = grid
                        .extract_islands(offset_to_slice, true)
                        .map_err(|e| ModuleError::fatal(1, e.to_string()))?;
                    let slice_area =
                        grid.filter_islands_by_samples(slice_islands, &island_samples(&carry));

                    // Shrinking extraction: canonical samples the support
                    // polygons intersected with the extracted islands.
                    let propagate_islands = grid
                        .extract_islands(offset_to_propagate, true)
                        .map_err(|e| ModuleError::fatal(1, e.to_string()))?;
                    let seeded = host::clip_polygons(
                        &carry,
                        &propagate_islands,
                        ClipOperation::Intersection,
                    );
                    let propagate_area =
                        grid.filter_islands_by_samples(propagate_islands, &island_samples(&seeded));

                    // The propagation carry and printed area are the
                    // rasterizer's own output. The former asymmetric clamp was
                    // deliberately removed; the territory bar below is
                    // re-applied to both extractions because it must hold on
                    // the emitted geometry, not only on the pre-grid carry.
                    carry = propagate_area;

                    // The grid extraction snaps to macro blocks, so both
                    // extracted areas can bulge back across the territory
                    // boundary the clip above enforced. The bar is
                    // PnP-specific (ticket 19) and has no canonical
                    // counterpart, so canonical's ordering says nothing here;
                    // the invariant "this family never crosses into foreign
                    // territory" is the whole point of the bar and must hold
                    // on the emitted geometry, not merely on the pre-grid
                    // carry. Re-apply it to both extractions.
                    carry = self.clip_to_territory(
                        carry,
                        support_analysis,
                        &obj.object_id,
                        &candidate.region_id,
                        &candidate.variant_chain,
                        layer,
                    );
                    self.clip_to_territory(
                        slice_area,
                        support_analysis,
                        &obj.object_id,
                        &candidate.region_id,
                        &candidate.variant_chain,
                        layer,
                    )
                }
            };
            if carry.is_empty() {
                // Only reachable under `Agg`: the grid extraction can starve the
                // carry where the legacy difference did not. It must decline
                // identically rather than silently truncate the column.
                blocked_at = Some(layer);
                break;
            }
            let printed = if let Some(belt_floor) = self.belt_floor {
                let z = layer_plan.layers[layer as usize].z;
                carry = belt_floor.clip_polygons_above_floor(&carry, z);
                belt_floor.clip_polygons_above_floor(&printed, z)
            } else {
                printed
            };
            if printed.is_empty() {
                break;
            }
            propagated_by_layer.insert(layer, printed);
            if carry.is_empty() {
                break;
            }
        }
        if propagated_by_layer.is_empty() && blocked_at.is_none() {
            return Ok(());
        }
        if let Some(layer) = blocked_at {
            // The object closes off every route below this layer. The demand
            // is unmet and must be recorded as such — never silently
            // dropped, and never tunnelled through the model.
            let _ = output.push_diagnostic(Diagnostic {
                severity: DiagnosticSeverity::Warn,
                code: 1203,
                layer: Some(layer as i32),
                object_id: Some(obj.object_id.clone()),
                message: format!(
                    "traditional body rejected: complete body intersects model occupancy at layer {layer}"
                ),
            });
            return push_declined(
                output,
                obj,
                candidate,
                demand_id,
                SupportPlanDeclineReason::NoRoute,
            );
        }
        let support_step = if self.support_layer_height_mm > 0.0 && model_layer_height > 0.0 {
            (self.support_layer_height_mm / model_layer_height)
                .round()
                .max(1.0) as u32
        } else {
            1
        };
        // With one-layer support stepping, the contact layer is the model
        // facing layer and the interface anchors one layer below it. Larger
        // support steps already land on the computed emit layer.
        // `emit_top_layer` is the first printed layer. The configured band is
        // counted from that layer; subtracting one here made every top band
        // one layer too wide (1->2, 2->3, 3->4).
        let interface_top_layer = emit_top_layer;

        // F-36. Canonical `bottom_contact_layers_and_layer_support_areas`
        // builds the floor from `intersection(top_surfaces, supports_projected)`
        // and then expands it by one support-flow width — the floor covers only
        // the part of the column that actually lands on a model top surface.
        // This planner marked the *whole* layer cross-section BottomInterface,
        // so a column landing half on the model and half on the plate printed
        // dense interface over the plate half too.
        let bottom_contact_area: Vec<ExPolygon> = match model_termination_layer {
            None => Vec::new(),
            Some(term_layer) => {
                let surfaces: Vec<ExPolygon> = support_analysis
                    .termination_surfaces
                    .iter()
                    .filter(|surface| {
                        surface.object_id == obj.object_id
                            && surface.region_id == candidate.region_id
                            && surface.variant_chain == candidate.variant_chain
                            && surface.global_support_layer_index == term_layer
                    })
                    .flat_map(|surface| surface.polygons.iter().cloned())
                    .collect();
                // The floor is derived from the termination surfaces but the
                // landed footprint lives on the advanced lowest emitted layer.
                let landed = propagated_by_layer
                    .get(&termination_layer)
                    .cloned()
                    .unwrap_or_default();
                let contact = host::clip_polygons(&landed, &surfaces, ClipOperation::Intersection);
                if contact.is_empty() || self.line_width_mm <= 0.0 {
                    contact
                } else {
                    let grown = host::offset_polygons(
                        &contact,
                        self.line_width_mm,
                        OffsetJoinType::Miter,
                        0.0,
                    );
                    if grown.is_empty() {
                        contact
                    } else {
                        grown
                    }
                }
            }
        };

        let is_interface_layer = |layer: u32| {
            let top = top_interface_layers > 0
                && layer >= interface_top_layer.saturating_sub(top_interface_layers - 1);
            let bottom = bottom_layers > 0
                && model_termination_layer.is_some()
                && layer < termination_layer + bottom_layers;
            top || bottom
        };
        let buffer_for_possible_coarse_order =
            self.independent_support_layer_height && self.support_layer_height_mm > 0.0;

        let lowest_emitted_layer = propagated_by_layer
            .keys()
            .next()
            .copied()
            .unwrap_or(termination_layer);
        for layer in (termination_layer..=emit_top_layer).rev() {
            let is_interface_layer = is_interface_layer(layer);
            // The termination layer always prints: it is where the column
            // actually lands. Skipping it because it failed the support-layer-
            // height modulo left the support stopping short of the plate.
            let is_termination_layer = layer == lowest_emitted_layer;
            // Enabled independent-height rows are buffered undecimated so D1a
            // can classify each bracket from the actual support-bearing run.
            // `emit_coarse_entries` then applies this same gate only outside
            // coarse brackets before deriving any intermediate planes.
            if !buffer_for_possible_coarse_order
                && !(emit_top_layer - layer).is_multiple_of(support_step)
                && !is_interface_layer
                && !is_termination_layer
            {
                continue;
            }
            let Some(layer_geometry) = propagated_by_layer.get(&layer) else {
                continue;
            };
            // Canonical keeps interface geometry distinct from the base and
            // subtracts it out (`SupportCommon.cpp`'s interface generation), so
            // a layer is either interface or body over any given area — never
            // both. These three roles previously carried byte-identical
            // regions, so an interface layer was extruded twice: once dense as
            // interface and again underneath as body.
            // F-49: top-interface membership depends only on the layer's
            // distance below the top contact, exactly as canonical
            // `generate_interface_layers` counts `top_interface_layers` down
            // from the contact layer. This additionally required
            // `layer != termination_layer || model_termination_layer.is_some()`,
            // which excluded the plate layer — so a column shorter than
            // `support_interface_top_layers` printed its bottom-most layer as
            // body even though it lies inside the roof band.
            let is_top_interface = top_interface_layers > 0
                && layer >= interface_top_layer.saturating_sub(top_interface_layers - 1);
            // A floor exists only where the column lands on the model.
            let is_bottom_interface = bottom_layers > 0
                && model_termination_layer.is_some()
                && layer < termination_layer + bottom_layers;
            let mut roles = Vec::new();
            if is_top_interface {
                roles.push(slicer_ir::SupportPlanRoleRegion {
                    role: slicer_ir::SupportPlanRole::TopInterface,
                    regions: layer_geometry.clone(),
                });
            } else if is_bottom_interface && !bottom_contact_area.is_empty() {
                // Only the part of the cross-section standing on the model top
                // surface is floor; the remainder keeps printing as body.
                let floor = host::clip_polygons(
                    layer_geometry,
                    &bottom_contact_area,
                    ClipOperation::Intersection,
                );
                let remainder = host::clip_polygons(
                    layer_geometry,
                    &bottom_contact_area,
                    ClipOperation::Difference,
                );
                if !floor.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::BottomInterface,
                        regions: floor,
                    });
                }
                if !remainder.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::SupportBody,
                        regions: remainder,
                    });
                }
                if roles.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::SupportBody,
                        regions: layer_geometry.clone(),
                    });
                }
            } else {
                roles.push(slicer_ir::SupportPlanRoleRegion {
                    role: slicer_ir::SupportPlanRole::SupportBody,
                    regions: layer_geometry.clone(),
                });
            }
            let z = layer_plan.layers[layer as usize].z;
            // ADR-0076 (packet orca-feature-gaps_61): `traditional-base-pattern:<value>`
            // removed (pattern selection is holder-only via `support_base_fill_holder`).
            let mut capabilities: Vec<String> = Vec::new();
            // Canonical `LoopInterfaceProcessor::generate` runs on
            // `top_contact_layer` only: the highest support layer of the
            // column, which is the top of the `TopInterface` roof band. The
            // layer projection delivered to `Layer::Support` carries only one
            // layer's entries, so the planner names that layer explicitly for
            // the renderer.
            if is_top_interface && layer == emit_top_layer {
                capabilities.push("support-top-contact".to_string());
            }
            let entry = SupportPlanEntry {
                global_layer_index: layer as i32,
                object_id: obj.object_id.clone(),
                region_id: candidate.region_id.clone(),
                family_id: "traditional".to_string(),
                demand_ids: vec![demand_id.clone()],
                body_ids: vec![body_id.clone()],
                anchor_layer_index: layer,
                anchor_z: mm_to_units(z),
                roles,
                skeleton: None,
                capabilities,
                provenance: vec!["traditional-support-planner".to_string()],
                decline_reason: None,
                variant_chain: candidate.variant_chain.clone(),
            };
            // Every planned entry is buffered: `plan_for_object` unions the
            // ones that share a support-region identity before any of them
            // reaches `output`. Declines still go straight to `output` -
            // aggregation drops them before the identity check.
            pending_entries.push(entry);
        }

        Ok(())
    }

    fn emit_coarse_entries(
        &self,
        layer_plan: &LayerPlanView,
        entries: &mut Vec<SupportPlanEntry>,
        intermediate_plane_indices: &mut BTreeMap<i64, i32>,
        sink: &mut Vec<SupportPlanEntry>,
    ) -> Result<(), ModuleError> {
        if self.support_layer_height_mm <= 0.0 {
            return Ok(());
        }

        // Coarse support is local to one object/region run. Physical rows are
        // deduplicated only for bracket derivation; all genuine entries survive.
        let mut regions: Vec<String> = entries.iter().map(|e| e.region_id.clone()).collect();
        regions.sort();
        regions.dedup();
        let mut retained = Vec::new();
        let mut synthesized: Vec<(SupportPlanEntry, f64)> = Vec::new();
        let mut coarse_used = false;
        let mut coarse_membership = Vec::<(String, u32, u32, i64, i64)>::new();
        let mut removed = std::collections::BTreeSet::new();
        for region in regions {
            let mut indexed_rows: Vec<usize> = entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.region_id == region && e.global_layer_index >= 0)
                .map(|(i, _)| i)
                .collect();
            indexed_rows.sort_by_key(|&i| (entries[i].anchor_z, entries[i].anchor_layer_index));
            let mut rows: Vec<usize> = Vec::new();
            for index in indexed_rows {
                if let Some(last) = rows.last_mut() {
                    if entries[*last].anchor_z == entries[index].anchor_z {
                        let is_interface = |entry: &SupportPlanEntry| {
                            entry.roles.iter().any(|role| {
                                matches!(
                                    role.role,
                                    slicer_ir::SupportPlanRole::TopInterface
                                        | slicer_ir::SupportPlanRole::BaseInterface
                                        | slicer_ir::SupportPlanRole::BottomInterface
                                )
                            })
                        };
                        if !is_interface(&entries[*last]) && is_interface(&entries[index]) {
                            *last = index;
                        }
                        continue;
                    }
                }
                rows.push(index);
            }
            let mut runs: Vec<Vec<usize>> = Vec::new();
            for row in rows {
                if runs.last().is_some_and(|run| {
                    entries[*run.last().unwrap()].anchor_layer_index + 1
                        == entries[row].anchor_layer_index
                }) {
                    runs.last_mut().unwrap().push(row);
                } else {
                    runs.push(vec![row]);
                }
            }
            for run in runs {
                let is_interface = |index: usize| {
                    entries[index].roles.iter().any(|role| {
                        matches!(
                            role.role,
                            slicer_ir::SupportPlanRole::TopInterface
                                | slicer_ir::SupportPlanRole::BaseInterface
                                | slicer_ir::SupportPlanRole::BottomInterface
                        )
                    })
                };
                let mut interfaces: Vec<usize> =
                    run.iter().copied().filter(|&i| is_interface(i)).collect();
                interfaces.dedup_by_key(|&mut i| entries[i].anchor_z);
                let mut bracket_pairs: Vec<(usize, usize)> = interfaces
                    .windows(2)
                    .filter_map(|pair| {
                        let lower = pair[0];
                        let upper = pair[1];
                        run.iter()
                            .copied()
                            .any(|index| {
                                entries[index].anchor_z > entries[lower].anchor_z
                                    && entries[index].anchor_z < entries[upper].anchor_z
                                    && !is_interface(index)
                            })
                            .then_some((lower, upper))
                    })
                    .collect();
                if bracket_pairs.is_empty() {
                    let lower = *run.first().unwrap();
                    let upper = *run.last().unwrap();
                    if entries[lower].anchor_z < entries[upper].anchor_z {
                        bracket_pairs.push((lower, upper));
                    }
                }
                for (lower_index, upper_index) in bracket_pairs {
                    let lower = &entries[lower_index];
                    let upper = &entries[upper_index];
                    let covered: Vec<usize> = run
                        .iter()
                        .copied()
                        .filter(|&i| {
                            entries[i].anchor_z >= lower.anchor_z
                                && entries[i].anchor_z <= upper.anchor_z
                        })
                        .collect();
                    let local_support_gap = covered
                        .windows(2)
                        .map(|rows| entries[rows[1]].anchor_z - entries[rows[0]].anchor_z)
                        .filter(|gap| *gap > 0)
                        .max()
                        .unwrap_or(0);
                    let pitch_units = mm_to_units(self.support_layer_height_mm);
                    if local_support_gap == 0 || pitch_units < local_support_gap {
                        continue;
                    }
                    coarse_used = true;
                    let run_first_layer = entries[*run.first().unwrap()].anchor_layer_index;
                    let run_last_layer = entries[*run.last().unwrap()].anchor_layer_index;
                    coarse_membership.push((
                        region.clone(),
                        run_first_layer,
                        run_last_layer,
                        lower.anchor_z,
                        upper.anchor_z,
                    ));
                    for (i, entry) in entries.iter().enumerate() {
                        if entry.region_id == region
                            && entry.anchor_layer_index >= run_first_layer
                            && entry.anchor_layer_index <= run_last_layer
                            && entry.anchor_z > lower.anchor_z
                            && entry.anchor_z < upper.anchor_z
                            && entry
                                .roles
                                .iter()
                                .all(|r| r.role == slicer_ir::SupportPlanRole::SupportBody)
                        {
                            removed.insert(i);
                        }
                    }
                    for plane_mm in packet239d_coarse_planes(
                        lower.anchor_z,
                        upper.anchor_z,
                        self.support_layer_height_mm as f64,
                    ) {
                        let plane = (plane_mm * slicer_ir::UNITS_PER_MM).round() as i64;
                        let source_index = run
                            .iter()
                            .copied()
                            .rev()
                            .find(|&index| entries[index].anchor_z <= plane)
                            .unwrap_or(lower_index);
                        let source_z = entries[source_index].anchor_z;
                        let anchor_layer_index = layer_plan
                            .layers
                            .iter()
                            .enumerate()
                            .min_by_key(|(index, layer)| {
                                (mm_to_units(layer.z).abs_diff(plane), *index)
                            })
                            .map(|(index, _)| index as u32)
                            .unwrap_or(lower.anchor_layer_index);
                        // Prefer body geometry only within the same demanded
                        // body membership on the selected physical row.
                        for source in entries.iter().filter(|entry| {
                            entry.region_id == region
                                && entry.global_layer_index >= 0
                                && entry.anchor_layer_index >= run_first_layer
                                && entry.anchor_layer_index <= run_last_layer
                                && entry.anchor_z == source_z
                                && (entry.roles.iter().all(|role| {
                                    !matches!(
                                        role.role,
                                        slicer_ir::SupportPlanRole::TopInterface
                                            | slicer_ir::SupportPlanRole::BaseInterface
                                            | slicer_ir::SupportPlanRole::BottomInterface
                                    )
                                }) || !entries.iter().any(|candidate| {
                                    candidate.region_id == region
                                        && candidate.global_layer_index >= 0
                                        && candidate.anchor_layer_index >= run_first_layer
                                        && candidate.anchor_layer_index <= run_last_layer
                                        && candidate.anchor_z == source_z
                                        && candidate.body_ids == entry.body_ids
                                        && candidate.roles.iter().all(|role| {
                                            !matches!(
                                                role.role,
                                                slicer_ir::SupportPlanRole::TopInterface
                                                    | slicer_ir::SupportPlanRole::BaseInterface
                                                    | slicer_ir::SupportPlanRole::BottomInterface
                                            )
                                        })
                                }))
                        }) {
                            let mut clone = source.clone();
                            clone.anchor_layer_index = anchor_layer_index;
                            clone.anchor_z = plane;
                            clone.roles = clone
                                .roles
                                .into_iter()
                                .map(|role| slicer_ir::SupportPlanRoleRegion {
                                    role: slicer_ir::SupportPlanRole::SupportBody,
                                    regions: role.regions,
                                })
                                .collect();
                            synthesized.push((clone, plane_mm));
                        }
                    }
                }
            }
        }
        let mut rows_by_body = BTreeMap::<Vec<String>, Vec<usize>>::new();
        for (index, entry) in entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.global_layer_index >= 0 && entry.decline_reason.is_none())
        {
            rows_by_body
                .entry(entry.body_ids.clone())
                .or_default()
                .push(index);
        }
        for rows in rows_by_body.values() {
            let Some(emit_top_layer) = rows
                .iter()
                .map(|&index| entries[index].anchor_layer_index)
                .max()
            else {
                continue;
            };
            let termination_layer = rows
                .iter()
                .map(|&index| entries[index].anchor_layer_index)
                .min()
                .unwrap_or(emit_top_layer);
            let model_layer_height =
                layer_plan.layers[emit_top_layer as usize].effective_layer_height;
            let support_step = if model_layer_height > 0.0 {
                (self.support_layer_height_mm / model_layer_height)
                    .round()
                    .max(1.0) as u32
            } else {
                1
            };
            for &index in rows {
                let entry = &entries[index];
                let in_coarse_range = coarse_membership.iter().any(
                    |(region, run_first, run_last, lower_z, upper_z)| {
                        entry.region_id == *region
                            && entry.anchor_layer_index >= *run_first
                            && entry.anchor_layer_index <= *run_last
                            && entry.anchor_z >= *lower_z
                            && entry.anchor_z <= *upper_z
                    },
                );
                let is_interface = entry.roles.iter().any(|role| {
                    matches!(
                        role.role,
                        slicer_ir::SupportPlanRole::TopInterface
                            | slicer_ir::SupportPlanRole::BaseInterface
                            | slicer_ir::SupportPlanRole::BottomInterface
                    )
                });
                if !in_coarse_range
                    && !is_interface
                    && entry.anchor_layer_index != termination_layer
                    && !(emit_top_layer - entry.anchor_layer_index).is_multiple_of(support_step)
                {
                    removed.insert(index);
                }
            }
        }

        // The finer derivation must consume the locally decimated rows, not the
        // raw rows needed for D1a classification. This is the production D3
        // gate: rows in coarse brackets are retained as support_step=1 above;
        // every other body range keeps the pre-239d support-step modulo.
        if !coarse_used {
            let mut previous_by_body = BTreeMap::<Vec<String>, SupportPlanEntry>::new();
            for (index, entry) in entries.iter().enumerate() {
                if removed.contains(&index) {
                    continue;
                }
                if let Some(above) = previous_by_body.get(&entry.body_ids) {
                    let below_z = layer_plan.layers[entry.anchor_layer_index as usize].z;
                    let above_z = layer_plan.layers[above.anchor_layer_index as usize].z;
                    for plane in packet239c_intermediate_planes(
                        below_z,
                        above_z,
                        self.support_layer_height_mm as f64,
                    ) {
                        let mut clone = entry.clone();
                        clone.anchor_z = plane;
                        // Searched over EVERY surviving grid row, not the
                        // partially built `retained`: `entries` is not ordered
                        // by plane, so a row occupying this plane can still be
                        // ahead of the cursor.
                        let occupant = grid_index_at_plane(
                            entries
                                .iter()
                                .enumerate()
                                .filter(|(index, _)| !removed.contains(index))
                                .map(|(_, row)| row),
                            &clone,
                        );
                        clone.global_layer_index = match occupant {
                            Some(grid_index) => grid_index,
                            None => {
                                next_intermediate_plane_index(intermediate_plane_indices, plane)?
                            }
                        };
                        retained.push(clone);
                    }
                }
                previous_by_body.insert(entry.body_ids.clone(), entry.clone());
                retained.push(entry.clone());
            }
            sink.append(&mut retained);
            return Ok(());
        }

        retained.extend(
            entries
                .iter()
                .enumerate()
                .filter(|(index, _)| !removed.contains(index))
                .map(|(_, entry)| entry.clone()),
        );
        for rows in rows_by_body.values() {
            let mut surviving: Vec<usize> = rows
                .iter()
                .copied()
                .filter(|index| !removed.contains(index))
                .collect();
            surviving.sort_by_key(|&index| entries[index].anchor_z);
            for pair in surviving.windows(2) {
                let lower = &entries[pair[0]];
                let upper = &entries[pair[1]];
                let in_same_coarse_bracket = coarse_membership.iter().any(
                    |(region, run_first, run_last, lower_z, upper_z)| {
                        lower.region_id == *region
                            && lower.anchor_layer_index >= *run_first
                            && upper.anchor_layer_index <= *run_last
                            && lower.anchor_z >= *lower_z
                            && upper.anchor_z <= *upper_z
                    },
                );
                if in_same_coarse_bracket {
                    continue;
                }
                let lower_z = layer_plan.layers[lower.anchor_layer_index as usize].z;
                let upper_z = layer_plan.layers[upper.anchor_layer_index as usize].z;
                for plane in packet239c_intermediate_planes(
                    lower_z,
                    upper_z,
                    self.support_layer_height_mm as f64,
                ) {
                    let mut clone = lower.clone();
                    clone.anchor_z = plane;
                    synthesized.push((clone, plane as f64 / slicer_ir::UNITS_PER_MM));
                }
            }
        }
        // Canonical candidate grouping happens before plane identity assignment.
        const EPSILON_MM: f64 = 1e-4;
        synthesized.sort_by(|left, right| left.1.total_cmp(&right.1));
        let mut start = 0;
        while start < synthesized.len() {
            let mut end = start + 1;
            while end < synthesized.len() && synthesized[end].1 - synthesized[start].1 <= EPSILON_MM
            {
                end += 1;
            }
            let midpoint_mm = (synthesized[start].1 + synthesized[end - 1].1) / 2.0;
            let midpoint = (midpoint_mm * slicer_ir::UNITS_PER_MM).round() as i64;
            for (entry, _) in &mut synthesized[start..end] {
                entry.anchor_z = midpoint;
                entry.anchor_layer_index = layer_plan
                    .layers
                    .iter()
                    .enumerate()
                    .min_by_key(|(index, layer)| (mm_to_units(layer.z).abs_diff(midpoint), *index))
                    .map(|(index, _)| index as u32)
                    .unwrap_or(entry.anchor_layer_index);
            }
            start = end;
        }
        let mut synthesized_keys = std::collections::BTreeSet::new();
        synthesized.retain(|(entry, _)| {
            synthesized_keys.insert((
                entry.global_layer_index,
                entry.object_id.clone(),
                entry.region_id.clone(),
                entry.body_ids.clone(),
                entry.anchor_z,
            ))
        });
        for (entry, _) in &mut synthesized {
            entry.global_layer_index = match grid_index_at_plane(retained.iter(), entry) {
                Some(grid_index) => grid_index,
                None => next_intermediate_plane_index(intermediate_plane_indices, entry.anchor_z)?,
            };
        }
        retained.extend(synthesized.into_iter().map(|(entry, _)| entry));
        retained.sort_by_key(|entry| entry.anchor_z);
        entries.clear();
        entries.extend(retained);
        sink.append(entries);
        Ok(())
    }
}

/// Packet 239c (Step 2): canonical `generate_support_layers`
/// (`Support/SupportCommon.cpp`) intermediate-row stepping for one vertical
/// gap between two bracketing support rows.
///
/// Canonical rule (flag-independent there; gated here by
/// `independent_support_layer_height`):
/// `n_layers_extra = ceil((dist - EPSILON) / max_support_layer_height)`,
/// `step = dist / n_layers_extra`, `print_z = bottom_z + k * step`.
///
/// `below_z_mm` / `above_z_mm` are the two bracketing support planes
/// (ascending, mm). Returns the k = 1..n rows strictly between the brackets,
/// in canonical units, ascending. EPSILON is canonical's 1e-4 mm — exactly
/// one canonical unit. Insertion happens only when the configured pitch is
/// finer than the gap (`n >= 2`), so the bracketing grid planes themselves
/// never move and no plane is duplicated, deleted, or inverted.
/// Deterministic: pure function of the pair plus the pitch. Mirrors the
/// identically-named helper in `tree-support-planner/src/lib.rs`.
fn packet239c_intermediate_planes(below_z_mm: f32, above_z_mm: f32, pitch_mm: f64) -> Vec<i64> {
    const EPSILON_MM: f64 = 1e-4;
    let below_units = slicer_ir::mm_to_units(below_z_mm);
    let above_units = slicer_ir::mm_to_units(above_z_mm);
    if pitch_mm <= 0.0 || above_units <= below_units {
        return Vec::new();
    }
    let dist = (above_z_mm - below_z_mm) as f64;
    let n = ((dist - EPSILON_MM) / pitch_mm).ceil();
    if n < 2.0 {
        return Vec::new();
    }
    let step = dist / n;
    let n = n as i64;
    (1..n)
        .map(|k| slicer_ir::mm_to_units((below_z_mm as f64 + k as f64 * step) as f32))
        .filter(|plane| *plane > below_units && *plane < above_units)
        .collect()
}

fn packet239d_coarse_planes(below_units: i64, above_units: i64, pitch_mm: f64) -> Vec<f64> {
    const EPSILON_MM: f64 = 1e-4;
    if pitch_mm <= 0.0 || above_units <= below_units {
        return Vec::new();
    }
    let below_mm = below_units as f64 / slicer_ir::UNITS_PER_MM;
    let above_mm = above_units as f64 / slicer_ir::UNITS_PER_MM;
    let dist = above_mm - below_mm;
    let n = ((dist - EPSILON_MM) / pitch_mm).ceil().max(1.0) as i64;
    (1..=n)
        .map(|k| {
            if k == n {
                above_mm
            } else {
                below_mm + dist * k as f64 / n as f64
            }
        })
        // The aligned upper plane is the surviving real bracket entry, not a
        // synthesized body clone.
        .filter(|plane| *plane > below_mm && *plane < above_mm)
        .collect()
}

/// The `global_layer_index` of a retained GRID row that already occupies this
/// synthesized row's `(object_id, region_id, variant_chain, anchor_z)`, if one
/// does.
///
/// Packet 239c inserts an intermediate row wherever the gap between two
/// consecutive surviving rows of one body exceeds the support pitch. That
/// midpoint can land exactly on a grid plane - and that grid plane can still be
/// occupied by a row of the SAME object and region belonging to a DIFFERENT
/// body, because the support-step decimation is per body membership: it removes
/// one body's row at the plane while another body's row survives there.
///
/// Measured in `coarse_intermediate_plane_on_occupied_grid_plane_publishes_one_entry`
/// (`tests/traditional_family_tdd.rs`): body 2's grid row at `anchor_z` 6000 is
/// decimated, then re-inserted across the resulting 4000 -> 8000 gap at the
/// midpoint 6000, where body 1's grid row still sits.
///
/// Minting a synthesized index there would publish TWO entries for one physical
/// plane of one region. It is not two identities:
/// `SupportPlanIR` admits one entry per `(global_layer_index, object_id,
/// region_id)`, and one region at one plane is one support region. Adopting the
/// grid row's index lets `merge_region_identity_entries` fold the pair, which is
/// exactly what the neighbouring planes in that fixture already do when both
/// body columns reach them on the grid. As in the tree
/// planner, the resolution is a MERGE, never a new fatal invariant.
///
/// Declined rows are excluded: a decline records a candidate that was never
/// planned, so it owns no plane.
fn grid_index_at_plane<'a>(
    rows: impl IntoIterator<Item = &'a SupportPlanEntry>,
    synthesized: &SupportPlanEntry,
) -> Option<i32> {
    rows.into_iter()
        .find(|row| {
            row.decline_reason.is_none()
                && row.global_layer_index >= 0
                && row.object_id == synthesized.object_id
                && row.region_id == synthesized.region_id
                && row.variant_chain == synthesized.variant_chain
                && row.anchor_z == synthesized.anchor_z
        })
        .map(|row| row.global_layer_index)
}

fn next_intermediate_plane_index(
    intermediate_plane_indices: &mut BTreeMap<i64, i32>,
    plane: i64,
) -> Result<i32, ModuleError> {
    let plane_ordinal = i32::try_from(intermediate_plane_indices.len())
        .map_err(|_| ModuleError::fatal(1, "too many intermediate traditional-support planes"))?;
    let next_index = i32::MIN
        .checked_add(plane_ordinal)
        .ok_or_else(|| ModuleError::fatal(1, "too many intermediate traditional-support planes"))?;
    Ok(*intermediate_plane_indices
        .entry(plane)
        .or_insert(next_index))
}

/// Union the planned entries that share one `(global_layer_index, object_id,
/// region_id, ordered variant_chain, anchor_z)` support-region identity, so the
/// plan this module publishes satisfies the identity the IR enforces.
///
/// This is the producer-side invariant, deliberately retained: **one
/// `SupportPlanEntry` exists per support-region identity, and the producer is
/// what guarantees it.** It is the producer-side fix. The 2026-09-03 grilling
/// REVERSED the earlier plan to delete this function once the host merged on
/// declared identity - a host that merges correctly is a convenience, never
/// this planner's safety net, and the two are not interchangeable (the host
/// sees every family's plans at once; only the producer can say what its own
/// region identities are meant to be).
///
/// `SupportPlanIR::duplicate_region_identity` (`crates/slicer-ir/src/slice_ir.rs`),
/// checked by `Blackboard::commit_support_plan`
/// (`crates/slicer-runtime/src/blackboard.rs`), admits exactly ONE entry per
/// `(global_layer_index, object_id, region_id, variant_chain)`. This planner emits one entry
/// per *candidate* per layer, so an object/region carrying several demands
/// whose columns reach a common layer produces several entries for one
/// identity; without this merge the commit is rejected outright.
///
/// Merge semantics: role regions are concatenated per role kind (no clipping,
/// so no planned area is lost), and the identity lists are extended then
/// deduplicated. `anchor_z` is part of the key rather than merged over: within
/// one exact source `(object_id, region_id, variant_chain)` a layer index maps
/// to a single physical plane (the direct path derives `anchor_z` from the
/// layer's `z`, and `next_intermediate_plane_index` mints one synthetic index
/// per plane), so no group can hold two planes, and independent support rows
/// that deliberately carry distinct planes keep distinct indices.
///
/// That last sentence is an invariant, not a hope, so the strict public helper
/// checks it. The strict merge REJECTS - returning `ModuleError::fatal` rather
/// than publishing - when
/// either direction of the layer/plane correspondence breaks within one plan:
///
/// - two entries share `(global_layer_index, object_id, region_id,
///   variant_chain)` but carry different `anchor_z` (one layer index claiming
///   two planes); or
/// - two entries share `(object_id, region_id, variant_chain, anchor_z)` but
///   carry different `global_layer_index` (one plane claiming two layer
///   indices).
///
/// The second rule was scoped by index space in packet 241b and is UNSCOPED
/// again for the strict helper. It was scoped because the coarse
/// path could put a grid row and a synthesized intermediate row on one
/// `anchor_z`; that was a producer defect, not legitimate output, and it is
/// fixed at the producer by `grid_index_at_plane`. Every entry is born with a
/// grid index (`layer as i32`), and the only negative indices come from
/// `next_intermediate_plane_index`, whose two call sites both consult
/// `grid_index_at_plane` first - so a plane of one object/region/chain is
/// owned by a grid index or by one minted index, never both, and the literal
/// rule holds.
/// The planner's private layer-plan-aware wrapper is the one deliberate
/// exception: 240a's unshifted Z representation gives a raft grid row and a
/// model grid row the same `anchor_z`, while their global indices remain
/// distinct. It allows only that pair when both indices are actual duplicate-Z
/// rows in the supplied layer plan; synthesized rows still fail the strict
/// correspondence check.
/// Pinned by `merge_rejects_grid_and_synthesized_rows_claiming_one_plane` and
/// `coarse_intermediate_plane_on_occupied_grid_plane_publishes_one_entry`.
///
/// Either shape means the identity the merge keys on has stopped naming a
/// single physical thing, and merging would then either fuse two planes or
/// split one. Failing here names the disagreeing identity; failing downstream
/// surfaces as an opaque commit rejection with no producer context.
///
/// Declined entries pass through untouched: aggregation converts them to
/// diagnostics and drops them before the identity check, so they neither need
/// nor tolerate merging. They are also exempt from the consistency check above,
/// for the same reason - a decline records a candidate that was never planned.
///
/// One consequence is deliberate. Host `validate_entry`
/// (`crates/slicer-wasm-host/src/support_aggregation.rs`) runs per entry BEFORE
/// its union, so it sees the merged entry. Since the ADR-0059 Ruling 3
/// amendment (DEV-174 repair) `in_routing_cell` (bbox span <=
/// `MAX_BODY_EXTENT_UNITS` per body cross-section) measures each role region
/// on its own, so merging columns cannot trip it; the exact-Z occupancy check
/// still applies to the union of a region's columns rather than to each
/// column. Despite its name, `in_routing_cell` is a pure maximum-body-extent
/// bound - it assigns no entry to a cell and partitions nothing - so this
/// widens what the remaining check measures, not which entries are compared
/// against each other.
pub fn merge_region_identity_entries(
    entries: &mut Vec<SupportPlanEntry>,
) -> Result<(), ModuleError> {
    merge_region_identity_entries_with_plane_aliases(entries, &BTreeMap::new())
}

/// Merge planner rows while allowing the explicit duplicate-Z grid rows that
/// the positive raft band creates. `LayerPlanView` has no raft marker yet, but
/// a duplicate Z in this view can only come from that band: ordinary global
/// model layers are deduplicated by the layer planner. Synthesized negative
/// indices are never aliases because they are absent from this map.
fn merge_region_identity_entries_with_layer_plan(
    entries: &mut Vec<SupportPlanEntry>,
    layer_plan: &LayerPlanView,
) -> Result<(), ModuleError> {
    let mut indices_by_plane = BTreeMap::<i64, BTreeSet<i32>>::new();
    for layer in &layer_plan.layers {
        indices_by_plane
            .entry(mm_to_units(layer.z))
            .or_default()
            .insert(layer.global_layer_index as i32);
    }
    indices_by_plane.retain(|_, indices| indices.len() > 1);
    merge_region_identity_entries_with_plane_aliases(entries, &indices_by_plane)
}

fn merge_region_identity_entries_with_plane_aliases(
    entries: &mut Vec<SupportPlanEntry>,
    plane_aliases: &BTreeMap<i64, BTreeSet<i32>>,
) -> Result<(), ModuleError> {
    let mut merged: Vec<SupportPlanEntry> = Vec::with_capacity(entries.len());
    let mut index_by_identity: BTreeMap<
        (i32, String, String, Vec<(String, PaintValue)>, i64),
        usize,
    > = BTreeMap::new();
    // The two directions of the layer-index <-> plane correspondence, each
    // recording the first witness so a disagreement can name both sides.
    let mut plane_of_layer: BTreeMap<(i32, String, String, Vec<(String, PaintValue)>), i64> =
        BTreeMap::new();
    // Unscoped: every entry is born with a grid index, and the only
    // negative indices come from `next_intermediate_plane_index`, whose two
    // call sites both defer to `grid_index_at_plane` first. So a plane is owned
    // by a grid index or by one minted index, never both.
    let mut layer_of_plane: BTreeMap<(String, String, Vec<(String, PaintValue)>, i64), i32> =
        BTreeMap::new();
    for entry in entries.drain(..) {
        if entry.decline_reason.is_some() {
            merged.push(entry);
            continue;
        }
        match plane_of_layer.entry((
            entry.global_layer_index,
            entry.object_id.clone(),
            entry.region_id.clone(),
            entry.variant_chain.clone(),
        )) {
            btree_map::Entry::Vacant(slot) => {
                slot.insert(entry.anchor_z);
            }
            btree_map::Entry::Occupied(slot) if *slot.get() != entry.anchor_z => {
                return Err(ModuleError::fatal(
                    1,
                    format!(
                        "support plan identity disagreement: object '{}' region '{}' layer {}                          maps to two planes, anchor_z {} and {}",
                        entry.object_id,
                        entry.region_id,
                        entry.global_layer_index,
                        slot.get(),
                        entry.anchor_z
                    ),
                ));
            }
            btree_map::Entry::Occupied(_) => {}
        }
        match layer_of_plane.entry((
            entry.object_id.clone(),
            entry.region_id.clone(),
            entry.variant_chain.clone(),
            entry.anchor_z,
        )) {
            btree_map::Entry::Vacant(slot) => {
                slot.insert(entry.global_layer_index);
            }
            btree_map::Entry::Occupied(slot)
                if *slot.get() != entry.global_layer_index
                    && !plane_aliases.get(&entry.anchor_z).is_some_and(|indices| {
                        indices.contains(slot.get()) && indices.contains(&entry.global_layer_index)
                    }) =>
            {
                return Err(ModuleError::fatal(
                    1,
                    format!(
                        "support plan identity disagreement: object '{}' region '{}' plane                          anchor_z {} maps to two layer indices, {} and {}",
                        entry.object_id,
                        entry.region_id,
                        entry.anchor_z,
                        slot.get(),
                        entry.global_layer_index
                    ),
                ));
            }
            btree_map::Entry::Occupied(_) => {}
        }
        let identity = (
            entry.global_layer_index,
            entry.object_id.clone(),
            entry.region_id.clone(),
            entry.variant_chain.clone(),
            entry.anchor_z,
        );
        let Some(&index) = index_by_identity.get(&identity) else {
            index_by_identity.insert(identity, merged.len());
            merged.push(entry);
            continue;
        };
        let existing = &mut merged[index];
        existing.demand_ids.extend(entry.demand_ids);
        existing.body_ids.extend(entry.body_ids);
        for incoming_role in entry.roles {
            if let Some(role) = existing
                .roles
                .iter_mut()
                .find(|role| role.role == incoming_role.role)
            {
                role.regions.extend(incoming_role.regions);
            } else {
                existing.roles.push(incoming_role);
            }
        }
        existing.capabilities.extend(entry.capabilities);
        existing.provenance.extend(entry.provenance);
        if existing.skeleton.is_none() {
            existing.skeleton = entry.skeleton;
        }
        dedup_sorted(&mut existing.demand_ids);
        dedup_sorted(&mut existing.body_ids);
        dedup_sorted(&mut existing.capabilities);
        dedup_sorted(&mut existing.provenance);
    }
    *entries = merged;
    Ok(())
}

/// Deduplicate and sort an identity list, matching `dedup_sorted` in
/// `crates/slicer-wasm-host/src/support_aggregation.rs` so the module-side and
/// host-side unions agree on the shape of a merged entry.
fn dedup_sorted(values: &mut Vec<String>) {
    values.sort();
    values.dedup();
}

fn push_declined(
    output: &mut SupportGeometryOutput,
    obj: &MeshObjectView,
    candidate: &SupportAnalysisCandidate,
    demand_id: String,
    reason: SupportPlanDeclineReason,
) -> Result<(), ModuleError> {
    output
        .push_support_plan_entry(SupportPlanEntry {
            global_layer_index: candidate.global_layer_index as i32,
            object_id: obj.object_id.clone(),
            region_id: candidate.region_id.clone(),
            family_id: "traditional".to_string(),
            demand_ids: vec![demand_id],
            body_ids: Vec::new(),
            anchor_layer_index: candidate.global_layer_index,
            anchor_z: candidate.z_units,
            roles: Vec::new(),
            skeleton: None,
            capabilities: Vec::new(),
            provenance: vec!["traditional-support-planner".to_string()],
            decline_reason: Some(reason),
            variant_chain: candidate.variant_chain.clone(),
        })
        .map_err(|e| ModuleError::fatal(1, format!("push_support_plan failed: {e}")))?;
    Ok(())
}

fn push_policy_declined(
    output: &mut SupportGeometryOutput,
    obj: &MeshObjectView,
    candidate: &SupportAnalysisCandidate,
) -> Result<(), ModuleError> {
    output
        .push_support_plan_entry(SupportPlanEntry {
            global_layer_index: candidate.global_layer_index as i32,
            object_id: obj.object_id.clone(),
            region_id: candidate.region_id.clone(),
            family_id: "traditional".to_string(),
            demand_ids: Vec::new(),
            body_ids: Vec::new(),
            anchor_layer_index: candidate.global_layer_index,
            anchor_z: candidate.z_units,
            roles: Vec::new(),
            skeleton: None,
            capabilities: Vec::new(),
            provenance: vec!["traditional-support-planner".to_string()],
            decline_reason: Some(SupportPlanDeclineReason::DeclinedPolicy),
            variant_chain: candidate.variant_chain.clone(),
        })
        .map_err(|e| ModuleError::fatal(1, format!("push_support_plan failed: {e}")))?;
    Ok(())
}

/// Resolve the canonical support family for one candidate from the host's
/// exact full-source assignments `(object_id, region_id, ordered
/// variant_chain)`.
///
/// Returns `None` when the host made no assignment for this exact source, in
/// which case the planner plans nothing for it. `PrePass::SupportAnalysis` is
/// the single authority; a planner that falls back to its own family can
/// publish entries for regions region routing assigned elsewhere, and the
/// resulting disagreement is silent (see the tree planner's `candidate_family`).
/// A pair-only match is never a fallback: two sources of one region that differ
/// only by ordered chain carry independent assignments.
fn candidate_family(
    candidate: &SupportAnalysisCandidate,
    analysis: &SupportAnalysisView,
) -> Option<String> {
    analysis
        .family_of(
            &candidate.object_id,
            &candidate.region_id,
            &candidate.variant_chain,
        )
        .map(|family| canonical_support_family_alias(Some(family)))
}

/// Resolve the global support selection to the family vocabulary shared by
/// the planner and both renderers. Orca-style `support_type` aliases remain
/// accepted, with the legacy key taking precedence when both are present.
fn canonical_support_family(config: &ConfigView) -> String {
    let value = config
        .get("support_type")
        .or_else(|| config.get("support_family"))
        .and_then(|value| match value {
            ConfigValue::String(value) => Some(value.as_str()),
            _ => None,
        });
    value
        .map(|value| canonical_support_family_alias(Some(value)))
        .unwrap_or_else(|| "traditional".to_string())
}

fn canonical_support_family_alias(value: Option<&str>) -> String {
    slicer_ir::canonical_support_family(value).to_string()
}

/// Return the model-occupancy polygons for one (object, region, layer) triple.
/// Ports canonical `SupportGridPattern::island_samples`.
///
/// Each expolygon is shrunk slightly, then up to four contour points are taken
/// at a fixed stride from every surviving polygon; the result is sorted, which
/// is what lets `filter_islands_by_samples` binary-search it. Canonical skips
/// expolygons whose contour has two points or fewer; here the pre-inset contour
/// is used as the fallback when the inset collapses the polygon entirely, so a
/// thin-but-real island still contributes a sample.
///
/// This lives in `lib.rs`, not `agg_raster.rs`: it needs a polygon offset, and
/// the rasterizer module is deliberately free of one.
fn island_samples(expolys: &[ExPolygon]) -> Vec<Point2> {
    let mut pts: Vec<Point2> = Vec::new();
    for expoly in expolys {
        let single = std::slice::from_ref(expoly);
        let inset =
            host::offset_polygons(single, ISLAND_SAMPLE_INSET_MM, OffsetJoinType::Miter, 0.0);
        let sampled: &[ExPolygon] = if inset.is_empty() { single } else { &inset };
        for ex in sampled {
            let points = &ex.contour.points;
            if points.len() <= 2 {
                continue;
            }
            let stride = points.len().div_ceil(4).max(1);
            pts.extend(points.iter().step_by(stride).take(4).copied());
        }
    }
    pts.sort_unstable_by_key(|p| (p.x, p.y));
    pts
}

fn occupancy_at(
    analysis: &SupportAnalysisView,
    object_id: &str,
    region_id: &str,
    variant_chain: &[(String, PaintValue)],
    layer: u32,
) -> Vec<ExPolygon> {
    analysis
        .model_occupancy
        .iter()
        .filter(|entry| {
            entry.object_id == object_id
                && entry.region_id == region_id
                && entry.variant_chain.as_slice() == variant_chain
                && entry.global_support_layer_index == layer
        })
        .flat_map(|entry| entry.polygons.iter().cloned())
        .collect()
}

/// Whether any polygon in `a` overlaps any polygon in `b` (positive area).
fn expolygons_overlap(a: &[ExPolygon], b: &[ExPolygon]) -> bool {
    !host::clip_polygons(a, b, ClipOperation::Intersection).is_empty()
}

/// Packet 05 (module-canonical-parity) step 2: the support extrusion flow's
/// resolved spacing (`support_flow_spacing_mm`, MX-003). These tests read the
/// private field from inside the crate; the external `agg_rasterizer_tdd`
/// binary cannot, which is why step 1 carries only the emission half of
/// AC-N1.
#[cfg(test)]
mod tests {
    use super::*;
    use slicer_sdk::test_prelude::ConfigViewBuilder;

    /// A config view seeding every key `SupportPlanner::from_config` requires
    /// at its manifest default, with the MX-003 width inputs under test
    /// overridden. `support_line_width` arrives as a `ConfigValue` so the
    /// percent form (`FloatOrPercent`) sits beside the plain floats.
    fn planner_view(
        line_width: f64,
        layer_height: f64,
        nozzle_diameter: f64,
        support_line_width: ConfigValue,
    ) -> ConfigView {
        let builder = ConfigViewBuilder::new()
            .bool("enable_support", true)
            .int("support_interface_top_layers", 2)
            .int("support_interface_bottom_layers", -1)
            .float("support_top_z_distance", 0.2)
            .float("support_layer_height_mm", 0.0)
            .bool("independent_support_layer_height", true)
            .float("support_object_xy_distance", 0.35)
            .float("support_object_first_layer_gap", 0.2)
            .float("support_bottom_z_distance", 0.2)
            .float("line_width", line_width)
            .float("support_base_pattern_spacing", 2.5)
            .float("nozzle_diameter", nozzle_diameter)
            .float("layer_height", layer_height);
        let builder = match support_line_width {
            ConfigValue::Float(w) => builder.float("support_line_width", w),
            ConfigValue::FloatOrPercent { value, is_percent } => {
                builder.float_or_percent("support_line_width", value, is_percent)
            }
            other => panic!("unsupported support_line_width fixture value: {other:?}"),
        };
        builder.build()
    }

    /// AC-2 (MX-003): the resolved spacing is canonical's rounded-rectangle
    /// spacing, graded against analytic f32 literals -- never against a call
    /// to `line_width_to_spacing`, which would grade the production formula
    /// against a re-implementation of itself (docs/22_test_quality.md §2.1).
    // The AC-2 analytic literals are kept verbatim (0.357_079_63 / 0.757_079_63
    // / 0.157_079_63); f32 rounds 0.757_079_63 to the same bits as 0.7570796,
    // which is all the lint objects to (the seam-planner-default precedent).
    #[allow(clippy::excessive_precision)]
    #[test]
    fn support_flow_spacing_matches_canonical_rounded_rectangle() {
        // Auto sentinel 0.0: the fallback chain lands on the 0.4 mm line
        // width, and canonical `Flow::rounded_rectangle_extrusion_spacing`
        // gives 0.4 - 0.2 * (1 - PI/4).
        let auto =
            SupportPlanner::from_config(&planner_view(0.4, 0.2, 0.4, ConfigValue::Float(0.0)))
                .expect("auto support_line_width config is valid");
        assert!(
            (auto.support_flow_spacing_mm - 0.357_079_63_f32).abs() <= 1e-6,
            "auto support_line_width must resolve to 0.357_079_63, got {}",
            auto.support_flow_spacing_mm
        );

        // Explicit 0.8 mm support line width.
        let wide =
            SupportPlanner::from_config(&planner_view(0.4, 0.2, 0.4, ConfigValue::Float(0.8)))
                .expect("explicit support_line_width config is valid");
        assert!(
            (wide.support_flow_spacing_mm - 0.757_079_63_f32).abs() <= 1e-6,
            "support_line_width=0.8 must resolve to 0.757_079_63, got {}",
            wide.support_flow_spacing_mm
        );

        // "50%" of the 0.4 mm nozzle diameter -> 0.2 mm absolute.
        let percent = SupportPlanner::from_config(&planner_view(
            0.4,
            0.2,
            0.4,
            ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
        ))
        .expect("percent support_line_width config is valid");
        assert!(
            (percent.support_flow_spacing_mm - 0.157_079_63_f32).abs() <= 1e-6,
            "support_line_width=50% of a 0.4 mm nozzle must resolve to 0.157_079_63, got {}",
            percent.support_flow_spacing_mm
        );
    }

    /// AC-N1 (MX-003 negative), `--lib` half: at `support_line_width = 0.02`
    /// with `layer_height = 0.2`, 0.02 < 0.2 * (1 - PI/4) so
    /// `line_width_to_spacing` returns `Err`; the resolution must fall back to
    /// the width itself instead of panicking or inverting, and the agg arm's
    /// offset derivation on that field stays non-negative. The external half
    /// (emission only) lives in `tests/agg_rasterizer_tdd.rs`.
    #[test]
    fn sub_correction_support_line_width_falls_back() {
        let planner =
            SupportPlanner::from_config(&planner_view(0.4, 0.2, 0.4, ConfigValue::Float(0.02)))
                .expect("a sub-correction support_line_width must not fail from_config");
        // Asserted first so a RED records the offset mismatch with the field's
        // actual value in the message.
        let offset = mm_to_units(planner.support_flow_spacing_mm) / 2 + OFFSET_TO_SLICE_EPSILON;
        assert_eq!(
            offset, 101,
            "the agg arm's offset derivation on the fallen-back spacing must be 101 (non-negative); support_flow_spacing_mm = {}",
            planner.support_flow_spacing_mm
        );
        assert_eq!(
            planner.support_flow_spacing_mm, 0.02,
            "the degenerate spacing falls back to the width itself"
        );
    }
}

/// Packet 08 numeric-guard tests (AC-8/AC-N8). Bare `#[cfg(test)]` module,
/// separate from the feature-gated `property_tests`.
#[cfg(test)]
mod numeric_guard_tests {
    use super::*;
    use slicer_sdk::test_prelude::ConfigViewBuilder;

    /// A config view seeding every key `SupportPlanner::from_config` requires
    /// at its manifest default (mirrors `tests::planner_view`).
    fn planner_config() -> ConfigView {
        ConfigViewBuilder::new()
            .bool("enable_support", true)
            .int("support_interface_top_layers", 2)
            .int("support_interface_bottom_layers", -1)
            .float("support_top_z_distance", 0.2)
            .float("support_layer_height_mm", 0.0)
            .bool("independent_support_layer_height", true)
            .float("support_object_xy_distance", 0.35)
            .float("support_object_first_layer_gap", 0.2)
            .float("support_bottom_z_distance", 0.2)
            .float("line_width", 0.4)
            .float("support_base_pattern_spacing", 2.5)
            .float("nozzle_diameter", 0.4)
            .float("layer_height", 0.2)
            .float("support_line_width", 0.0)
            .build()
    }

    /// AC-8/AC-N8 (packet 08, M-02): `plan_candidate` declines a candidate
    /// instead of underflowing `num_layers - 1` when `layer_plan.layers` is
    /// empty. Pre-fix the `min(num_layers - 1)` clamp panicked on `0 - 1` in
    /// debug builds. The decline pushes exactly one entry whose
    /// `decline_reason` is `Some(NoRoute)` with empty `body_ids`, empty
    /// `roles` and a `None` skeleton — no fabricated geometry.
    #[test]
    fn plan_candidate_declines_on_empty_layer_plan() {
        let planner =
            SupportPlanner::from_config(&planner_config()).expect("planner config is valid");
        let obj = MeshObjectView {
            object_id: "obj-1".to_string(),
            ..Default::default()
        };
        let layer_plan = LayerPlanView { layers: Vec::new() };
        let analysis = SupportAnalysisView::default();
        // A candidate with real geometry, so the decline is unambiguously the
        // empty-plan guard and not the empty-geometry decline.
        let candidate = SupportAnalysisCandidate {
            id: 7,
            geometry: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 { x: 0, y: 0 },
                        Point2 { x: 1000, y: 0 },
                        Point2 { x: 1000, y: 1000 },
                    ],
                },
                holes: Vec::new(),
            }],
            object_id: "obj-1".to_string(),
            region_id: "region-0".to_string(),
            global_layer_index: 0,
            ..Default::default()
        };
        let mut pending_entries = Vec::new();
        let mut output = SupportGeometryOutput::new();

        planner
            .plan_candidate(
                &obj,
                &layer_plan,
                &analysis,
                &candidate,
                &mut pending_entries,
                &mut output,
            )
            .expect("an empty layer plan declines the candidate instead of erroring");

        let entries = output.entries();
        assert_eq!(
            entries.len(),
            1,
            "exactly one SupportPlanEntry must be pushed, got {}",
            entries.len()
        );
        let entry = &entries[0];
        assert_eq!(
            entry.decline_reason,
            Some(SupportPlanDeclineReason::NoRoute),
            "the empty-plan decline reason must be NoRoute"
        );
        assert!(
            entry.body_ids.is_empty(),
            "a declined entry carries no body_ids"
        );
        assert!(entry.roles.is_empty(), "a declined entry carries no roles");
        assert!(
            entry.skeleton.is_none(),
            "a declined entry carries no skeleton"
        );

        // AC-N8: the anchor bound is scoped to entries that claim geometry
        // (`decline_reason.is_none()`). `anchor_layer_index` is `u32`, so on an
        // empty plan EVERY possible value is at or past the `len() == 0` bound
        // and the unqualified form of the criterion is unsatisfiable; the
        // filtered set is what the test asserts. The bound clause holds
        // vacuously here (the only entry emitted is the declined one) and is a
        // guard against a future second emission path, not the witness — the
        // discriminating assertions are the declined entry's own shape above,
        // which a fabricated-geometry regression fails.
        let claiming: Vec<&SupportPlanEntry> = entries
            .iter()
            .filter(|entry| entry.decline_reason.is_none())
            .collect();
        for entry in &claiming {
            assert!(
                (entry.anchor_layer_index as usize) < layer_plan.layers.len(),
                "a geometry-claiming entry must anchor below the plan length"
            );
        }
        assert!(
            claiming.is_empty(),
            "on an empty plan no entry may claim geometry (the bound clause holds vacuously)"
        );
    }
}
