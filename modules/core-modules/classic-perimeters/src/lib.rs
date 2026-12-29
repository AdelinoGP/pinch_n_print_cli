// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PerimeterGenerator.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Classic perimeter generator module.
//!
//! Implements `LayerModule::run_perimeters` for the `Layer::Perimeters` stage.
//! Generates wall loops from slice contour polygons via iterative Clipper2
//! polygon insets (negative offsets).
//!
//! Per OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.cpp process_classic().

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::HashMap;

use slicer_core::algos::top_surface_expansion::{
    measure_centerline_length_in_region, top_fill_replaces_inner_walls, wall_band_around_polygon,
    TopOverlap, TopRegionQuery,
};
use slicer_core::flow::{
    bridging_flow, line_width_to_spacing, overhang_flow_point, resolve_overhang_flow,
    resolve_role_width, RoleWidthContext,
};
use slicer_core::perimeter_spatial::{
    expolygon_to_path3d_indexed, PathAnnotationMode, PerimeterSpatialContext,
};
use slicer_core::perimeter_utils::{
    apply_seam_paint_bias, build_wall_flags, generate_sharp_corner_seam_candidates, island_of,
    reorient_steep_walls, seam_paint_boxes, split_wall_loop_overhang, wall_sequence_reorder,
    LowerFootprint, OverhangWallSpec, SteepOverhangParams, SteepWallMeta, WallSequence, NO_ISLAND,
};
use slicer_core::polygon_ops::{
    difference, offset2_ex, opening_ex, opening_is_empty, remove_small_and_small_holes, union,
    OffsetJoinType as CoreJoin,
};
use slicer_core::top_surface_split::{split_top_surfaces, TopSurfaceSplit};
use slicer_ir::{
    units_to_mm, variable_width, ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D,
    ExtrusionRole, LoopType, PaintSemantic, PaintValue, Polygon, WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::{ClipOperation, OffsetJoinType as HostJoin};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// Classic perimeter generator.
///
/// Produces wall loops via iterative constant-width polygon insets.
/// Outer wall first, then inner walls, with remaining area as infill.
///
/// NOTE (P105 R2): Per-object/per-layer overridable config keys
/// (outer_wall_line_width, inner_wall_line_width, wall_sequence,
/// detect_thin_wall, filter_out_gap_fill, precise_outer_wall)
/// are read per-invocation from `_config` in `run_perimeters`, NOT cached here.
/// Only machine constants that cannot change mid-print are cached.
pub struct ClassicPerimeters {
    /// Number of wall loops to generate (Orca key `wall_loops`).
    wall_loops: u32,
    /// Arc tolerance for polygon offset operations (mm).
    perimeter_arc_tolerance: f32,
    /// OrcaSlicer `resolution`: slicing-time contour simplification tolerance,
    /// already clamped to canonical's 1 µm floor and converted to `Point2`
    /// units. Canonical reads it from the **print** config
    /// (`PerimeterGenerator`'s `m_scaled_resolution`), not from object config,
    /// so caching it at construction cannot miss a per-object override.
    resolution_units: f64,
}

/// Minimum enclosed area (workspace-unit², 1 unit² = 10⁻⁸ mm²) for a contour to
/// be treated as a real, offsettable island. A contour below this is degenerate:
/// a `<3`-vertex ring or a collinear zero-area sliver (`signed_area` returns 0.0
/// for `<3` vertices). Clipper's polygon offset does NOT make such a contour
/// vanish — it emits a spurious ~0.4 mm wall from empty input — so these are
/// dropped up front. The threshold is astronomically below any printable feature
/// (a 0.4 mm wall spans millions of unit²), so no thin-but-valid island is
/// touched; it rejects only genuinely degenerate contours.
const DEGENERATE_MIN_AREA_SQ_UNITS: f64 = 1.0;

/// Fatal module-error code for a wall width / layer height combination whose
/// rounded-cross-section spacing collapses to <= 0. Mirrors the identically
/// named constant in `arachne-perimeters`.
const ERR_NEGATIVE_SPACING: u32 = 1;

#[slicer_module]
impl LayerModule for ClassicPerimeters {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required read (packet 06 fail-closed semantics): the registry seeds
        // the manifest default into a bound view, so an absent key is a
        // contract violation, not a configurable fallback.
        let wall_loops = config.require_int("wall_loops")? as u32;

        let perimeter_arc_tolerance = config.require_float("perimeter_arc_tolerance")? as f32;
        let resolution = config.require_float("resolution")? as f32;
        // Canonical `PerimeterGenerator::process_classic`: arc fitting
        // tightens the surface simplification resolution by 0.2× unless fuzzy
        // skin is enabled. Fuzzy skin runs in its own module (`fuzzy-skin`),
        // so no `has_fuzzy_skin` flag reaches this perimeter stage today and
        // the `!has_fuzzy_skin` conjunct is explicitly always true until a
        // flag is exposed.
        let enable_arc_fitting = config.get_bool("enable_arc_fitting").unwrap_or(false);
        let has_fuzzy_skin = false;
        let effective_resolution_mm = if enable_arc_fitting && !has_fuzzy_skin {
            0.2 * resolution
        } else {
            resolution
        };

        Ok(Self {
            wall_loops,
            perimeter_arc_tolerance,
            resolution_units: slicer_sdk::contour_resolution::tolerance_units(
                effective_resolution_mm,
            ),
        })
    }

    /// `_paint` is intentionally unread in this module — consumed by Phase 2
    /// follow-up packet 102.
    fn run_perimeters(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // ── R2: Per-invocation config reads (P105) ───────────────────────
        // These 7 keys support per-object/per-layer overrides and MUST be read
        // from _config here, not cached at from_config.
        let legacy_line_width = match _config.get("line_width") {
            Some(ConfigValue::Float(w)) if *w > 0.0 => *w as f32,
            // Auto sentinel (`0` or negative, canonical
            // `Flow::new_from_config_width`) or an absent key: 0.0 routes
            // through `resolve_role_width`, which falls back to
            // `1.125 * nozzle_diameter` — no hardcoded 0.4 here.
            _ => 0.0,
        };
        // ── Nozzle diameter (packet 184 / D-164): read BEFORE the wall widths,
        //    because both widths are `float_or_percent` keys resolved against it
        //    (canonical `ratio_over = "nozzle_diameter"`). Its own fallback is
        //    `legacy_line_width` when that carries an explicit width, else the
        //    canonical 0.4 mm machine default — not `inner_wall_line_width`,
        //    which would be a read cycle. Also feeds the R4 threshold and
        //    bridging flow.
        let nozzle_diameter = _config
            .get_float("nozzle_diameter")
            .map(|v| v as f32)
            .unwrap_or(if legacy_line_width > 0.0 {
                legacy_line_width
            } else {
                0.4
            });
        // Canonical `Flow::new_from_config_width` treats a non-percent value
        // <= 0 as the *auto* sentinel and defers to `Flow::auto_extrusion_width`,
        // which returns `1.125 * nozzle_diameter` for both `frExternalPerimeter`
        // and `frPerimeter`. `resolve_role_width` implements that fallback; a
        // zero `legacy_line_width` is the auto sentinel, not a literal width.
        let bridge_line_width =
            _config.require_abs_value("bridge_line_width", nozzle_diameter as f64)? as f32;
        let width_context = RoleWidthContext {
            line_width: legacy_line_width,
            nozzle_diameter,
            // The four wall-width keys are typed `float_or_percent` with
            // `base_key = "nozzle_diameter"` in the manifest: read with
            // `require_abs_value` against the nozzle base, NOT `require_float`
            // (packet 06 locked assumption, mirrors arachne-perimeters).
            bridge_line_width,
            initial_layer_line_width: _config
                .require_abs_value("initial_layer_line_width", nozzle_diameter as f64)?
                as f32,
            outer_wall_line_width: _config
                .require_abs_value("outer_wall_line_width", nozzle_diameter as f64)?
                as f32,
            inner_wall_line_width: _config
                .require_abs_value("inner_wall_line_width", nozzle_diameter as f64)?
                as f32,
            ..RoleWidthContext::default()
        };
        let outer_wall_line_width = resolve_role_width(
            ExtrusionRole::OuterWall,
            layer_index == 0,
            false,
            &width_context,
        );
        let inner_wall_line_width = resolve_role_width(
            ExtrusionRole::InnerWall,
            layer_index == 0,
            false,
            &width_context,
        );
        let wall_sequence = match _config.get("wall_sequence") {
            Some(ConfigValue::String(s)) => match s.as_str() {
                "InnerOuter" => WallSequence::InnerOuter,
                "OuterInner" => WallSequence::OuterInner,
                "InnerOuterInner" => WallSequence::InnerOuterInner,
                _ => WallSequence::InnerOuter,
            },
            _ => WallSequence::InnerOuter,
        };
        let detect_thin_wall = _config.require_bool("detect_thin_wall")?;
        // Packet 108: absolute turn-angle threshold (degrees) gating seam-candidate
        // emission to sharp corners only, instead of every outer-wall vertex.
        let seam_candidate_angle_threshold_deg =
            _config.require_float("seam_candidate_angle_threshold_deg")? as f32;
        let filter_out_gap_fill = _config.require_float("filter_out_gap_fill")? as f32;
        // Medial-axis backend gate (diagnose 2026-06-24). On painted slices the
        // gap-fill / thin-wall medial axis can OOM-abort boostvoronoi on degenerate
        // per-color cell gaps (cube_fuzzyPainted). Until the medial axis is isolated
        // in a worker subprocess, skip it for painted slices (`slice_has_paint`
        // injected by the host) unless the user explicitly opts back in via
        // `gap_fill_medial_axis_on_painted`. Unpainted models keep full parity.
        // (D-150, 2026-07-11: `slice_has_paint` was declared here but never
        // actually injected by any host code, making this gate permanently
        // inert until `slicer_runtime::run_slice`/`run.rs` was fixed to set it
        // whenever any `ObjectMesh` carries `paint_data`.)
        let gap_fill_medial_axis_on_painted =
            _config.require_bool("gap_fill_medial_axis_on_painted")?;
        let slice_has_paint = _config.require_bool("slice_has_paint")?;
        let medial_axis_enabled = gap_fill_medial_axis_on_painted || !slice_has_paint;
        if !medial_axis_enabled && layer_index == 0 {
            slicer_sdk::host::log_warn(
                "medial-axis-skipped reason=backend-unstable scope=painted-slice \
                 (set gap_fill_medial_axis_on_painted=true to re-enable)",
            );
        }
        // R1: precise_outer_wall — gated on wall_sequence==InnerOuter (AC-7, P105).
        // OrcaSlicer PerimeterGenerator.cpp:1501-1506,1644
        let precise_outer_wall_raw = _config.require_bool("precise_outer_wall")?;
        let precise_outer_wall =
            precise_outer_wall_raw && matches!(wall_sequence, WallSequence::InnerOuter);

        // layer_height (packet 150 step 5): needed alongside nozzle_diameter
        // by bridging_flow's thick_bridges round-cross-section formula
        // (D-104g); threaded through emit_walls the same way nozzle_diameter
        // already is.
        let layer_height = _config.require_float("layer_height")? as f32;

        let base_wall_count = _config
            .get_int("wall_loops")
            .map(|n| n as u32)
            .unwrap_or(self.wall_loops);
        // extra_perimeters (T-070/T-071, P108): per-region bonus wall count.
        // OrcaSlicer PerimeterGenerator.cpp —
        // `int loop_number = this->config->wall_loops + surface.extra_perimeters - 1;`
        // (0-indexed loops). Translated to an actual wall count, this is simply
        // `wall_loops + extra_perimeters`.
        let extra_perimeters = _config.require_int("extra_perimeters")?.max(0) as u32;
        let base_wall_count = base_wall_count + extra_perimeters;
        // alternate_extra_wall: canonical `process_classic` and
        // `process_arachne` (`PerimeterGenerator.cpp`) carry a byte-identical
        // guard `alternate_extra_wall && layer_id % 2 == 1 && !m_spiral_vase &&
        // sparse_infill_density > 0` that does `loop_number++`. `loop_number`
        // is 0-indexed, so the wall count is `loop_number + 1` — the bump is
        // exactly one extra wall. Applied AFTER the `extra_perimeters` addition
        // (canonical folds both into the same `loop_number`) and BEFORE the
        // `only_one_wall_first_layer` clamp below, so the clamp still wins on
        // the first layer, matching canonical's ordering. The arachne module
        // expresses the same +1 wall as `max_bead_count += 2`, per canonical's
        // `max_bead_count = 2 * inset_count` in `WallToolPaths::generate`.
        let alternate_extra_wall = _config.require_bool("alternate_extra_wall")?;
        // Canonical `spiral_mode` (host key, default false; legacy
        // `spiral_vase` resolves through CONFIG_KEY_ALIASES). Absent in a
        // direct ConfigView fixture means the host default false.
        let spiral_mode = _config.get_bool("spiral_mode").unwrap_or(false);
        let sparse_infill_density = _config.require_float("sparse_infill_density")?;
        let base_wall_count = if alternate_extra_wall
            && layer_index % 2 == 1
            && !spiral_mode
            && sparse_infill_density > 0.0
        {
            base_wall_count + 1
        } else {
            base_wall_count
        };
        // extra_perimeters_on_overhangs (T-077, P108): add ONE extra wall loop
        // inside the region's overhang footprint (region.overhang_areas()),
        // leaving the rest of the region at the base wall count. Additive
        // with the plain extra_perimeters bonus above (independent branch in
        // the planar path); never applies to the non-planar shell branch,
        // which returns before this code runs.
        let extra_perimeters_on_overhangs =
            _config.require_bool("extra_perimeters_on_overhangs")?;
        // Narrow-island smaller-width override (T-072/T-073, P108). See
        // `classify_narrow_island` for the classification rule; these three
        // keys are per-invocation (not per-object/per-layer overridable yet).
        // Required reads: every key below is declared in the manifest, so a
        // bound view always holds its registry default.
        let smaller_perimeter_line_width =
            _config.require_float("smaller_perimeter_line_width")? as f32;
        let small_perimeter_threshold = _config.require_float("small_perimeter_threshold")? as f32;
        let narrow_loop_length_threshold_mm =
            _config.require_float("narrow_loop_length_threshold_mm")? as f32;
        let only_one_wall_top = _config.require_bool("only_one_wall_top")?;
        // P94 (packet orca-feature-gaps_73): inner-wall replacement over top
        // surfaces is gated on canonical `top_fill_replaces_inner_walls`.
        // `top_shell_layers` and `top_surface_expansion` are host-owned keys
        // co-declared in this manifest; `top_surface_density` is read
        // opportunistically (absent -> canonical 100%) until ticket 221 lands.
        let top_shell_layers_cfg = _config.get_int("top_shell_layers").unwrap_or(3).max(0) as u32;
        let top_surface_density_pct = config_top_surface_density_pct(_config);
        let top_surface_expansion = _config.get_float("top_surface_expansion").unwrap_or(0.0);
        let replace_inner_walls = top_fill_replaces_inner_walls(
            top_shell_layers_cfg,
            top_surface_density_pct,
            top_surface_expansion,
        );
        // min_width_top_surface (D-152, packet 184): the erosion threshold that
        // gates the `only_one_wall_top` single-wall collapse. Canonical
        // `PerimeterGenerator::split_top_surfaces` resolves it with
        // `get_abs_value` against the perimeter width — it is a
        // `coFloatOrPercent` key (`PrintConfigDef::init_fff_params`), NOT a raw
        // mm float, and it is NOT a per-loop wall-width comparison: a top
        // sub-area narrower than the threshold is eroded out of the top portion
        // and therefore keeps the full configured wall count. Applied at the
        // split call site below; mirrors `arachne-perimeters`'
        // `emit_only_one_wall_top_second_pass`. `0.0` (the manifest default)
        // leaves the gate OFF. Canonical additionally floors the threshold at
        // `ext_perimeter_spacing/2 + 10`; packet 184 deliberately does not port
        // that floor ([FWD-2]), matching the already-landed arachne half.
        let min_width_top =
            _config.require_abs_value("min_width_top_surface", inner_wall_line_width as f64)?;
        let only_one_wall_first_layer = _config.require_bool("only_one_wall_first_layer")?;
        // Canonical `process_classic` (`PerimeterGenerator.cpp`) gates
        // the single-wall clamp on `this->layer_id == object_config->raft_layers`
        // — the first *printed* layer, which is 0 only when no raft is
        // configured. PnP's equivalent of canonical `raft_layers` is
        // `support_raft_layers` (same semantics, same default 0); it is declared
        // in this manifest so the read is live rather than dropped by
        // `ConfigView::from_declared`.
        //
        // Canonical additionally AND-gates on `has_bottom_shell_layers`
        // (`bottom_shell_layers > 0`). That conjunct is deliberately NOT ported:
        // PnP's `bottom_shell_layers` is a host `ResolvedConfig` field
        // constrained to [1, 10], so the predicate is unconditionally true here
        // and porting it would be dead code. Revisit if that range ever admits 0.
        let raft_layers = _config.require_int("support_raft_layers")?.max(0) as u32;
        // Steep-overhang wall reversal (packet 55): all four keys are required
        // reads (packet 06). The threshold stays in raw float-or-percent form
        // because classic resolves it per loop against the role width
        // (outer_wall_line_width at perimeter_index 0, inner otherwise).
        let overhang_reverse = _config.require_bool("overhang_reverse")?;
        let detect_overhang_wall = _config.require_bool("detect_overhang_wall")?;
        let overhang_reverse_internal_only =
            _config.require_bool("overhang_reverse_internal_only")?;
        let (threshold_value, threshold_is_percent) =
            slicer_sdk::config_resolution::require_float_or_percent(
                _config,
                "overhang_reverse_threshold",
            )?;
        let steep_params = SteepOverhangParams {
            eligible: overhang_reverse && layer_index % 2 == 1 && layer_index > raft_layers,
            detect_overhang_wall,
            internal_only: overhang_reverse_internal_only,
            threshold_value,
            threshold_is_percent,
            nozzle_diameter_mm: nozzle_diameter as f64,
            second_arm: false,
            bbox_growth_units: 1,
        };
        let layer_wall_count = if only_one_wall_first_layer && layer_index == raft_layers {
            1
        } else {
            base_wall_count
        };
        // Wall and gap-fill paths carry the neutral speed factor: the emitted
        // feedrate is the host `FeedrateConfig` decision for the role. The raw
        // `outer_wall_speed` / `inner_wall_speed` / `gap_infill_speed` keys feed
        // `FeedrateConfig` directly, so dividing them by a private `BASE_SPEED`
        // here double-counted every user-set speed (wayfinder ticket 134;
        // ticket 114 precedent).
        // bridge_flow / thick_bridges (packet 149, D4/D-104g): read once per
        // invocation, applied per-vertex in emit_walls wherever is_bridge is true.
        let bridge_flow_ratio = _config.require_float("bridge_flow")? as f32;
        let thick_bridges = _config.require_bool("thick_bridges")?;
        // Canonical overhang flow (`LayerRegion::bridging_flow(frPerimeter,
        // thick_bridges)`) used for every `ExtrusionRole::OverhangPerimeter`
        // span produced by the geometric split below.
        let overhang_flow = resolve_overhang_flow(
            bridge_flow_ratio,
            thick_bridges,
            nozzle_diameter,
            bridge_line_width,
            inner_wall_line_width,
            layer_height,
        );
        let (overhang_width_mm, overhang_flow_factor) =
            overhang_flow_point(&overhang_flow, inner_wall_line_width, layer_height, false);
        let overhang_spec = OverhangWallSpec::Constant {
            width_mm: overhang_width_mm,
            flow_factor: overhang_flow_factor,
        };

        // Consume-only-when-read (t20): the per-vertex overhang stamps are
        // read only by overhang-classifier-default, and only when its own
        // liveness predicate holds. Read the same predicate here so this
        // per-layer producer skips both spatial queries when nobody reads
        // them; when live, the exact same modes as before are used.
        let overhang_annotations_consumed =
            slicer_sdk::config_predicates::overhang_distances_consumed_or_inactive(_config);
        let planar_annotation_mode = if overhang_annotations_consumed {
            PathAnnotationMode::Planar
        } else {
            PathAnnotationMode::Unconsumed
        };
        let nonplanar_annotation_mode = if overhang_annotations_consumed {
            PathAnnotationMode::NonPlanarNoQuartile
        } else {
            PathAnnotationMode::Unconsumed
        };

        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            if region.polygons().is_empty() {
                continue;
            }
            let prev_layer_boundary = region.prev_layer_boundary();
            // Canonical `detect_overhang_wall && layer_id > raft_layers`
            // geometric split runs only when the layer actually carries an
            // overhang area (PnP's sparse boundary contract: empty
            // `overhang_areas()` means every wall lies inside the previous
            // footprint).
            let split_overhang_wall = detect_overhang_wall
                && layer_index > raft_layers
                && !region.overhang_areas().is_empty();
            let lower_footprint = if steep_params.eligible || split_overhang_wall {
                LowerFootprint::new(
                    prev_layer_boundary,
                    !region.overhang_areas().is_empty(),
                    nozzle_diameter as f64,
                )
            } else {
                // Feature off / ineligible layer: skip the union + offset work
                // entirely; `reorient_steep_walls` returns immediately.
                LowerFootprint::new(&[], false, nozzle_diameter as f64)
            };
            let overhang_split = split_overhang_wall.then_some(&overhang_spec);
            let spatial_context = PerimeterSpatialContext::new(
                prev_layer_boundary,
                region.overhang_band_width_mm(),
                region.bridge_areas(),
            );
            // ── Non-planar shell branch (T-074b/c/d, P108) ──────────────
            // Highest precedence: a region backed by a resolved SurfaceGroup
            // (region.nonplanar_surface.is_some() at the IR level) emits
            // exactly `shell_count` NonPlanarShell walls and nothing else —
            // no thin-wall, no gap-fill, no narrow-island override, no
            // extra_perimeters bonus, no infill. This module does not compute
            // per-vertex Z; that is a downstream concern.
            if let Some(surface_group) = region.surface_group() {
                self.emit_nonplanar_shells(
                    region.polygons(),
                    region.z(),
                    surface_group.shell_count,
                    outer_wall_line_width,
                    inner_wall_line_width,
                    layer_height,
                    output,
                    &spatial_context,
                    nonplanar_annotation_mode,
                )?;
                continue;
            }
            let top_shell = region.top_shell_index();
            // Top/bottom surfaces use the canonical larger overlap. The
            // object's bottom layer is always bottom-surface context; under the
            // positive-offset raft band that is global index `raft_layers`
            // (`support_raft_layers`, 0 without a raft) — the same
            // object-bottom discriminator established for the wall
            // clamp above, not the physical plate layer. A region at top-shell
            // depth zero is the topmost top-surface context.
            let overlap_key = if layer_index == raft_layers || top_shell == Some(0) {
                "top_bottom_infill_wall_overlap"
            } else {
                "infill_wall_overlap"
            };
            let infill_wall_overlap =
                _config.require_abs_value(overlap_key, inner_wall_line_width as f64)? as f32;
            // A topmost top sub-area unconditionally collapses to one wall. The
            // min_width_top_surface gate applies only to non-topmost sub-areas.
            // Canonical's topmost test is `upper_slices == nullptr`; PnP's
            // `top_shell == Some(0)` also fires on a ledge layer whose region
            // has an exposed top sub-area but continues upward, so only treat
            // it as topmost when the exposed top covers (or leaves unspecified)
            // the whole region.
            let top_fill = region.top_solid_fill();
            let is_topmost_top_region = top_shell == Some(0)
                && (top_fill.is_empty() || difference(region.polygons(), top_fill).is_empty());
            let wall_loops = if only_one_wall_top && is_topmost_top_region {
                1
            } else {
                layer_wall_count
            };
            let original_polygons = region.polygons();
            // OrcaSlicer `resolution` (site 1): canonical simplifies each
            // *surface* at the top of the wall pass
            // (`union_ex(surface.expolygon.simplify_p(surface_simplify_resolution))`).
            // This stage has no `Surface` decomposition, so the canonical
            // function runs on the region contour and each hole — the finest
            // granularity the seam owns. Everything downstream of here (wall
            // insets, narrow-island classification, the overhang sub-area
            // split, the infill boundary) therefore consumes simplified
            // geometry, exactly as canonical's wall pass does.
            let simplified = slicer_sdk::contour_resolution::simplify_p(
                original_polygons,
                self.resolution_units,
            );
            let polygons: &[ExPolygon] = &simplified;
            let z = region.z();
            if wall_loops == 0 {
                output.set_infill_areas(polygons.to_vec())?;
                continue;
            }
            let rid = *region.region_id();
            // Narrow-island override (T-072/T-073, P108): classify against the
            // full region polygon set, additive with extra_perimeters — the
            // narrow-island check only swaps the outer-wall width/spacing,
            // it does not change wall_loops.
            let region_outer_wall_line_width = if classify_narrow_island(
                polygons,
                small_perimeter_threshold,
                narrow_loop_length_threshold_mm,
                self.perimeter_arc_tolerance,
            ) {
                smaller_perimeter_line_width
            } else {
                outer_wall_line_width
            };
            // D14: painted FuzzySkin travels on variant_chain, not
            // segment_annotations; resolve once and apply per-vertex below.
            let region_fuzzy = region
                .variant_chain()
                .iter()
                .any(|(sem, val)| sem == "fuzzy_skin" && matches!(val, PaintValue::Flag(true)));
            let overhang_areas = region.overhang_areas();
            if extra_perimeters_on_overhangs && !overhang_areas.is_empty() {
                // T-077 (P108): one extra wall loop inside the overhang
                // footprint, base wall count elsewhere. Reuses the
                // intersection/difference + sliver-filter split utility
                // (generic mask split, despite its top-surface-flavoured
                // name/docs) with `region.overhang_areas()` as the mask.
                let split = split_top_surfaces(polygons, overhang_areas);
                if !split.top_portion.is_empty() {
                    self.emit_walls(
                        &split.top_portion,
                        original_polygons,
                        z,
                        region.segment_annotations(),
                        region_fuzzy,
                        true,
                        true,
                        output,
                        wall_loops + 1,
                        bridge_flow_ratio,
                        thick_bridges,
                        region_outer_wall_line_width,
                        inner_wall_line_width,
                        infill_wall_overlap,
                        wall_sequence,
                        precise_outer_wall,
                        detect_thin_wall,
                        nozzle_diameter,
                        layer_height,
                        filter_out_gap_fill,
                        rid,
                        medial_axis_enabled,
                        seam_candidate_angle_threshold_deg,
                        &spatial_context,
                        planar_annotation_mode,
                        &steep_params,
                        &lower_footprint,
                        overhang_split,
                        None,
                    )?;
                }
                if !split.non_top_portion.is_empty() {
                    self.emit_walls(
                        &split.non_top_portion,
                        original_polygons,
                        z,
                        region.segment_annotations(),
                        region_fuzzy,
                        true,
                        true,
                        output,
                        wall_loops,
                        bridge_flow_ratio,
                        thick_bridges,
                        region_outer_wall_line_width,
                        inner_wall_line_width,
                        infill_wall_overlap,
                        wall_sequence,
                        precise_outer_wall,
                        detect_thin_wall,
                        nozzle_diameter,
                        layer_height,
                        filter_out_gap_fill,
                        rid,
                        medial_axis_enabled,
                        seam_candidate_angle_threshold_deg,
                        &spatial_context,
                        planar_annotation_mode,
                        &steep_params,
                        &lower_footprint,
                        overhang_split,
                        None,
                    )?;
                }
            } else if only_one_wall_top
                && top_shell.is_some()
                && !is_topmost_top_region
                && replace_inner_walls
            {
                // P94: full-region wall onion, then drop inner loops over the
                // top region (canonical process_classic with
                // `top_fill_replaces_inner_walls` true).
                let split = apply_min_width_top_gate(
                    split_top_surfaces(polygons, top_fill),
                    min_width_top,
                    inner_wall_line_width,
                );
                let mode = OneWallTopMode::ReplaceInner {
                    non_top_portion: &split.non_top_portion,
                };
                self.emit_walls(
                    polygons,
                    original_polygons,
                    z,
                    region.segment_annotations(),
                    region_fuzzy,
                    true,
                    true,
                    output,
                    layer_wall_count,
                    bridge_flow_ratio,
                    thick_bridges,
                    region_outer_wall_line_width,
                    inner_wall_line_width,
                    infill_wall_overlap,
                    wall_sequence,
                    precise_outer_wall,
                    detect_thin_wall,
                    nozzle_diameter,
                    layer_height,
                    filter_out_gap_fill,
                    rid,
                    medial_axis_enabled,
                    seam_candidate_angle_threshold_deg,
                    &spatial_context,
                    planar_annotation_mode,
                    &steep_params,
                    &lower_footprint,
                    overhang_split,
                    Some(mode),
                )?;
            } else if only_one_wall_top && top_shell == Some(0) && !is_topmost_top_region {
                // Ledge layer whose region continues upward: canonical
                // `only_one_wall_top` without expansion keeps the full outer
                // wall and onions the inner loops over the non-top remainder.
                let split = apply_min_width_top_gate(
                    split_top_surfaces(polygons, top_fill),
                    min_width_top,
                    inner_wall_line_width,
                );
                let mode = OneWallTopMode::FallbackNonTop {
                    top_mask: &split.top_portion,
                };
                self.emit_walls(
                    polygons,
                    original_polygons,
                    z,
                    region.segment_annotations(),
                    region_fuzzy,
                    true,
                    true,
                    output,
                    layer_wall_count,
                    bridge_flow_ratio,
                    thick_bridges,
                    region_outer_wall_line_width,
                    inner_wall_line_width,
                    infill_wall_overlap,
                    wall_sequence,
                    precise_outer_wall,
                    detect_thin_wall,
                    nozzle_diameter,
                    layer_height,
                    filter_out_gap_fill,
                    rid,
                    medial_axis_enabled,
                    seam_candidate_angle_threshold_deg,
                    &spatial_context,
                    planar_annotation_mode,
                    &steep_params,
                    &lower_footprint,
                    overhang_split,
                    Some(mode),
                )?;
            } else if only_one_wall_top && matches!(top_shell, Some(n) if n > 0) {
                let split = apply_min_width_top_gate(
                    split_top_surfaces(polygons, top_fill),
                    min_width_top,
                    inner_wall_line_width,
                );
                if !split.top_portion.is_empty() {
                    self.emit_walls(
                        &split.top_portion,
                        original_polygons,
                        z,
                        region.segment_annotations(),
                        region_fuzzy,
                        true,
                        true,
                        output,
                        1,
                        bridge_flow_ratio,
                        thick_bridges,
                        region_outer_wall_line_width,
                        inner_wall_line_width,
                        infill_wall_overlap,
                        wall_sequence,
                        precise_outer_wall,
                        detect_thin_wall,
                        nozzle_diameter,
                        layer_height,
                        filter_out_gap_fill,
                        rid,
                        medial_axis_enabled,
                        seam_candidate_angle_threshold_deg,
                        &spatial_context,
                        planar_annotation_mode,
                        &steep_params,
                        &lower_footprint,
                        overhang_split,
                        None,
                    )?;
                }
                if !split.non_top_portion.is_empty() {
                    self.emit_walls(
                        &split.non_top_portion,
                        original_polygons,
                        z,
                        region.segment_annotations(),
                        region_fuzzy,
                        true,
                        true,
                        output,
                        layer_wall_count,
                        bridge_flow_ratio,
                        thick_bridges,
                        region_outer_wall_line_width,
                        inner_wall_line_width,
                        infill_wall_overlap,
                        wall_sequence,
                        precise_outer_wall,
                        detect_thin_wall,
                        nozzle_diameter,
                        layer_height,
                        filter_out_gap_fill,
                        rid,
                        medial_axis_enabled,
                        seam_candidate_angle_threshold_deg,
                        &spatial_context,
                        planar_annotation_mode,
                        &steep_params,
                        &lower_footprint,
                        overhang_split,
                        None,
                    )?;
                }
            } else {
                self.emit_walls(
                    polygons,
                    original_polygons,
                    z,
                    region.segment_annotations(),
                    region_fuzzy,
                    true,
                    true,
                    output,
                    wall_loops,
                    bridge_flow_ratio,
                    thick_bridges,
                    region_outer_wall_line_width,
                    inner_wall_line_width,
                    infill_wall_overlap,
                    wall_sequence,
                    precise_outer_wall,
                    detect_thin_wall,
                    nozzle_diameter,
                    layer_height,
                    filter_out_gap_fill,
                    rid,
                    medial_axis_enabled,
                    seam_candidate_angle_threshold_deg,
                    &spatial_context,
                    planar_annotation_mode,
                    &steep_params,
                    &lower_footprint,
                    overhang_split,
                    None,
                )?;
            }
        }

        Ok(())
    }
}

impl ClassicPerimeters {
    /// Returns the configured wall-loop count.
    pub fn wall_loops_count(&self) -> u32 {
        self.wall_loops
    }

    /// Emit wall loops (plus seam candidates and infill) for `polygons`.
    ///
    /// T-051/T-052: outer (i==0) uses `outer_wall_line_width`; inner (i>=1) uses
    /// `inner_wall_line_width`. The first inset is by `outer_wall_line_width / 2`
    /// (canonical `ext_perimeter_width / 2`); the i==1 inset is by
    /// `ext_perimeter_spacing2` and i>=2 by `perimeter_spacing` — both derived from
    /// Flow *spacing*, not line width (canonical `PerimeterGenerator::process_classic`).
    ///
    /// R1 (P105 AC-7): when `precise_outer_wall` is active (precise_outer_wall=true
    /// AND wall_sequence=InnerOuter), `ext_perimeter_spacing2` is instead the mean
    /// of the two *widths*, the first inset uses it, and inner walls are emitted
    /// before the outer wall.
    #[allow(clippy::too_many_arguments)]
    fn line_width_for(
        &self,
        perimeter_index: u32,
        outer_wall_line_width: f32,
        inner_wall_line_width: f32,
    ) -> f32 {
        if perimeter_index == 0 {
            outer_wall_line_width
        } else {
            inner_wall_line_width
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_walls(
        &self,
        polygons: &[ExPolygon],
        // Original, un-simplified region polygons. Paint annotations are
        // indexed by this contour's vertex order; `resolution` simplification
        // re-unions rings and may reorder their start vertex, so attribution
        // must not read the simplified set.
        original_polygons: &[ExPolygon],
        z: f32,
        segment_annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
        variant_fuzzy: bool,
        emit_outer: bool,
        emit_inner: bool,
        output: &mut PerimeterOutputBuilder,
        wall_loops: u32,
        bridge_flow_ratio: f32,
        thick_bridges: bool,
        outer_wall_line_width: f32,
        inner_wall_line_width: f32,
        infill_wall_overlap: f32,
        wall_sequence: WallSequence,
        precise_outer_wall: bool,
        detect_thin_wall: bool,
        nozzle_diameter: f32,
        layer_height: f32,
        filter_out_gap_fill: f32,
        region_id: u64,
        medial_axis_enabled: bool,
        seam_candidate_angle_threshold_deg: f32,
        context: &PerimeterSpatialContext,
        annotation_mode: PathAnnotationMode,
        steep_params: &SteepOverhangParams,
        lower_footprint: &LowerFootprint,
        overhang_split: Option<&OverhangWallSpec>,
        one_wall_top_mode: Option<OneWallTopMode<'_>>,
    ) -> Result<(), ModuleError> {
        // P109 degeneracy guard: a contour needs >=3 non-collinear vertices
        // (strictly positive enclosed area) to be offsettable. Clipper's polygon
        // offset of a degenerate contour (0-/2-vertex, or collinear zero-area)
        // does NOT vanish — it emits a spurious ~0.4 mm sliver, leaking phantom
        // Outer walls from empty input (mirrors the medial-axis
        // `axis.points.len() < 2` guard's spirit). Drop those contours up front
        // so BOTH the wall-offset loop and the thin-wall path below see only real
        // geometry. `remove_small_and_small_holes` retains a contour iff
        // |signed_area| >= min_area (and signed_area == 0 for <3 vertices); the
        // sub-unit² threshold removes exactly the degenerate contours while
        // leaving every thin-but-valid feature (millions of unit²) intact.
        let mut valid_polygons = polygons.to_vec();
        remove_small_and_small_holes(&mut valid_polygons, DEGENERATE_MIN_AREA_SQ_UNITS, 0.0);
        let polygons: &[ExPolygon] = &valid_polygons;

        // Generate wall loops via iterative insets.
        let mut current_polygons = polygons.to_vec();
        let mut all_wall_polygons: Vec<(u32, Vec<ExPolygon>)> = Vec::new();
        // Gap-fill (T-063/T-064): collect gaps BETWEEN consecutive perimeter
        // insets, matching OrcaSlicer PerimeterGenerator.cpp:1665-1670. Gaps are
        // only collected for INNER transitions (i >= 1): the region-boundary →
        // first-wall transition (i == 0) is NEVER a gap source, so the per-color
        // MMU bisector edge (ADR-0013 Model A — adjacent colors offset half a
        // line-width inward from the shared bisector) does NOT spawn phantom
        // gap-fill slivers along every color boundary. The previous single-shot
        // `difference_ex(current_polygons, infill_inset)` rang the entire
        // innermost contour (bisector included), flooding 300+ slivers per cube.
        let mut gaps: Vec<ExPolygon> = Vec::new();
        let mut one_wall_top_region: Vec<ExPolygon> = Vec::new();
        let fallback_top_mask: Option<&[ExPolygon]> = match &one_wall_top_mode {
            Some(OneWallTopMode::FallbackNonTop { top_mask }) => Some(*top_mask),
            _ => None,
        };

        // D-105 / T-052: canonical `PerimeterGenerator::process_classic` insets by
        // Flow *spacing* (rounded cross-section), not by line width:
        //   perimeter_spacing     = perimeter_flow.spacing()
        //   ext_perimeter_spacing = ext_perimeter_flow.spacing()
        //   ext_perimeter_spacing2 = precise_outer_wall && wall_sequence==InnerOuter
        //       ? 0.5 * (ext_perimeter_flow.width()   + perimeter_flow.width())
        //       : 0.5 * (ext_perimeter_flow.spacing() + perimeter_flow.spacing())
        // A width/layer-height pair whose spacing collapses to <= 0 is a fatal
        // config error, not a silently clamped inset.
        let ext_perimeter_spacing = line_width_to_spacing(outer_wall_line_width, layer_height)
            .map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))?;
        let perimeter_spacing = line_width_to_spacing(inner_wall_line_width, layer_height)
            .map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))?;
        let ext_perimeter_spacing2 = if precise_outer_wall {
            0.5 * (outer_wall_line_width + inner_wall_line_width)
        } else {
            0.5 * (ext_perimeter_spacing + perimeter_spacing)
        };

        for i in 0..wall_loops {
            let inset_delta = if i == 0 {
                // R1 (P105 AC-7): precise mode uses ext_perimeter_spacing2 for the
                // outer wall inset (same as the gap between outer and first inner);
                // otherwise canonical insets the first loop by ext_perimeter_width/2.
                // Canonical `process_classic` (`PerimeterGenerator.cpp`).
                if precise_outer_wall {
                    -ext_perimeter_spacing2
                } else {
                    -(outer_wall_line_width / 2.0)
                }
            } else if i == 1 {
                -ext_perimeter_spacing2
            } else {
                -perimeter_spacing
            };
            let inset_result = slicer_sdk::host::offset_polygons(
                &current_polygons,
                inset_delta,
                HostJoin::Miter,
                self.perimeter_arc_tolerance,
            );
            if inset_result.is_empty() {
                break;
            }
            // OrcaSlicer gap collection between perimeter (i-1) and perimeter i:
            // diff(offset(prev, -0.5d), offset(cur, +0.5d)) captures the region
            // where the actual spacing exceeds `d` (a true gap). Skipped at i==0.
            if i >= 1 {
                let distance = inset_delta.abs();
                let shrunk_prev = slicer_sdk::host::offset_polygons(
                    &current_polygons,
                    -(0.5 * distance),
                    HostJoin::Miter,
                    self.perimeter_arc_tolerance,
                );
                let grown_cur = slicer_sdk::host::offset_polygons(
                    &inset_result,
                    0.5 * distance,
                    HostJoin::Miter,
                    self.perimeter_arc_tolerance,
                );
                gaps.extend(slicer_sdk::host::clip_polygons(
                    &shrunk_prev,
                    &grown_cur,
                    ClipOperation::Difference,
                ));
            }
            all_wall_polygons.push((i, inset_result.clone()));
            current_polygons = inset_result;
            if i == 0 {
                match &one_wall_top_mode {
                    Some(OneWallTopMode::FallbackNonTop { top_mask }) => {
                        current_polygons = difference(&current_polygons, top_mask);
                    }
                    Some(OneWallTopMode::ReplaceInner { non_top_portion }) => {
                        one_wall_top_region = difference(&current_polygons, non_top_portion);
                    }
                    None => {}
                }
            }
        }

        // Final infill-transition gap (OrcaSlicer parity). The gap between the
        // innermost wall and where infill begins is ~empty for WIDE regions (the
        // infill fills the center, so shrunk-innermost and grown-infill meet) but
        // equals the whole leftover core for THIN features where no infill fits.
        // This captures thin arms/ribs as gap-fill without re-introducing the
        // per-color MMU bisector ring slivers — wide cells produce ~zero here.
        if !current_polygons.is_empty() {
            let distance = inner_wall_line_width;
            let infill_area = slicer_sdk::host::offset_polygons(
                &current_polygons,
                -distance,
                HostJoin::Miter,
                self.perimeter_arc_tolerance,
            );
            let shrunk_inner = slicer_sdk::host::offset_polygons(
                &current_polygons,
                -(0.5 * distance),
                HostJoin::Miter,
                self.perimeter_arc_tolerance,
            );
            let grown_infill = slicer_sdk::host::offset_polygons(
                &infill_area,
                0.5 * distance,
                HostJoin::Miter,
                self.perimeter_arc_tolerance,
            );
            gaps.extend(slicer_sdk::host::clip_polygons(
                &shrunk_inner,
                &grown_infill,
                ClipOperation::Difference,
            ));
        }

        // P94: canonical `process_classic` inner-wall reduction over the top
        // region. Only the `ReplaceInner` mode carries a non-empty region.
        let mut one_wall_top_reclaimed: Vec<ExPolygon> = Vec::new();
        let mut one_wall_top_kept_bands: Vec<ExPolygon> = Vec::new();
        if matches!(one_wall_top_mode, Some(OneWallTopMode::ReplaceInner { .. }))
            && !one_wall_top_region.is_empty()
        {
            if !gaps.is_empty() {
                gaps = difference(&gaps, &one_wall_top_region);
            }
            let query = TopRegionQuery::new(&one_wall_top_region);
            let grazing_tolerance = 2.0 * f64::from(inner_wall_line_width);
            let mut dropped_wall_bands: Vec<ExPolygon> = Vec::new();
            for (depth, wall_polys) in all_wall_polygons.iter_mut() {
                if *depth == 0 {
                    continue;
                }
                for poly in wall_polys.iter_mut() {
                    if !classify_and_reduce_ring(
                        &poly.contour,
                        &one_wall_top_region,
                        &query,
                        perimeter_spacing,
                        grazing_tolerance,
                        &mut dropped_wall_bands,
                        &mut one_wall_top_kept_bands,
                    ) {
                        poly.contour.points.clear();
                    }
                    poly.holes.retain(|hole| {
                        classify_and_reduce_ring(
                            hole,
                            &one_wall_top_region,
                            &query,
                            perimeter_spacing,
                            grazing_tolerance,
                            &mut dropped_wall_bands,
                            &mut one_wall_top_kept_bands,
                        )
                    });
                }
            }
            if !dropped_wall_bands.is_empty() {
                one_wall_top_reclaimed = difference(&dropped_wall_bands, &one_wall_top_region);
            }
        }

        let mut walls: Vec<slicer_ir::WallLoop> = Vec::new();
        let mut is_contour_flags: Vec<bool> = Vec::new();

        for (perimeter_index, wall_polys) in &all_wall_polygons {
            let is_outer = *perimeter_index == 0;
            // AC-22b: emit only the requested bands (outer-once / inner-per-cell).
            if (is_outer && !emit_outer) || (!is_outer && !emit_inner) {
                continue;
            }
            let role = if is_outer {
                ExtrusionRole::OuterWall
            } else {
                ExtrusionRole::InnerWall
            };
            // Neutral factor: the host emitter owns the absolute role speed
            // (wayfinder ticket 134; ticket 114 precedent).
            let speed_factor = 1.0;

            // Raw (pre-spacing) mm flow width for this wall's beads — reused
            // below by bridging_flow's thick_bridges round-cross-section
            // factor (packet 150 step 5): unlike arachne-perimeters, this
            // module never converts wall line widths to spacing, so no
            // flow_to_width recovery is needed. Constant across every ring
            // (contour and holes alike) at this wall depth.
            let bead_flow_width_mm = self.line_width_for(
                *perimeter_index,
                outer_wall_line_width,
                inner_wall_line_width,
            );

            // Builds one `WallLoop` for a single ring (a contour or a hole of
            // `wall_polys[poly_idx]`), or `None` if the ring degenerates to no
            // points. `is_contour=false` (a hole ring) always uses the honest
            // "no annotation available" default rather than misapplying the
            // parent contour's paint/reprojection data to unrelated hole
            // vertices — `build_wall_flags`'s index path AND its geometric
            // reprojection path (`nearest_original_vertex`) both only ever
            // search `.contour.points`, never `.holes`, so neither is
            // currently correct for a hole ring. D14 painted-variant fuzzy
            // skin still applies (it's whole-region, not per-vertex).
            let build_ring_wall = |ring: &Polygon, poly_idx: usize, is_contour: bool| {
                let mut points = expolygon_to_path3d_indexed(
                    ring,
                    z,
                    bead_flow_width_mm,
                    context,
                    annotation_mode,
                );
                if points.is_empty() {
                    return None;
                }
                let num_points = points.len();
                // Contour-vs-hole identity for `fuzzy-skin`'s canonical
                // `should_fuzzify` gate: a hole ring stays `LoopType::Hole`
                // at every depth while contour rings keep the depth-derived
                // Outer/Inner classification.
                let loop_type = if is_contour {
                    if is_outer {
                        LoopType::Outer
                    } else {
                        LoopType::Inner
                    }
                } else {
                    LoopType::Hole
                };

                let (mut feature_flags, boundary_type) = if is_contour {
                    // Paint annotations are indexed by the *original* region
                    // contour's vertex order. `resolution` simplification
                    // re-unions the ring through clipper, which can change the
                    // start vertex, so attribute against `original_polygons`
                    // rather than the simplified geometry the wall is built
                    // from. The offset ring's order no longer matches the
                    // original 1:1, so use the reprojection path for both the
                    // outer and inner walls.
                    let ring_pts: Option<&[slicer_ir::Point2]> = Some(&ring.points);
                    let orig_polys: Option<&[ExPolygon]> = Some(original_polygons);
                    build_wall_flags(
                        num_points,
                        poly_idx,
                        segment_annotations,
                        is_outer,
                        ring_pts,
                        orig_polys,
                        variant_fuzzy,
                    )
                } else {
                    build_wall_flags(
                        num_points,
                        usize::MAX,
                        segment_annotations,
                        false,
                        None,
                        None,
                        variant_fuzzy,
                    )
                };
                // Per-vertex is_bridge: set for each vertex strictly inside any bridge area.
                // ring.points has N entries (integer units); feature_flags has N+1
                // (closing repeat appended by expolygon_to_path3d_indexed). The closing repeat is
                // handled by mirror_first_to_last below.
                for (i, pt) in ring.points.iter().enumerate() {
                    if i < feature_flags.len() {
                        let is_bridge = context.is_bridge(pt);
                        feature_flags[i].is_bridge = is_bridge;
                        if is_bridge {
                            points[i].flow_factor = bridging_flow(
                                bridge_flow_ratio,
                                thick_bridges,
                                nozzle_diameter,
                                bead_flow_width_mm,
                                layer_height,
                            );
                        }
                    }
                }
                slicer_sdk::mirror_first_to_last(&mut feature_flags);

                Some(WallLoop {
                    perimeter_index: *perimeter_index,
                    loop_type,
                    path: ExtrusionPath3D {
                        points,
                        role: role.clone(),
                        speed_factor,
                        tool_index: None,
                        order_lock: None,
                    },
                    width_profile: WidthProfile {
                        widths: vec![bead_flow_width_mm; num_points],
                    },
                    feature_flags,
                    boundary_type,
                })
            };

            for (poly_idx, poly) in wall_polys.iter().enumerate() {
                if let Some(wall) = build_ring_wall(&poly.contour, poly_idx, true) {
                    walls.push(wall);
                    is_contour_flags.push(true);
                }
                // A hole surviving this wall depth is itself a real boundary
                // facing open space — it needs its own wall loop, exactly
                // like the contour, or the print gets zero boundary control
                // around the hole (D-150/gap-1 follow-up: `polygon_ops`
                // correctly nests holes now, so `wall_polys` no longer
                // smuggles a hole in as its own separate solid `ExPolygon`
                // the way the pre-fix flattening bug did).
                for hole in &poly.holes {
                    if let Some(wall) = build_ring_wall(hole, poly_idx, false) {
                        walls.push(wall);
                        is_contour_flags.push(false);
                    }
                }
            }
        }

        // Steep-overhang wall reversal (packet 55): detect per-island, per-class
        // flags over every wall of this call (role-width threshold test, no
        // arachne second arm) and reverse the steep closed loops in place,
        // before the precise_outer_wall split / wall_sequence_reorder.
        // Thin-wall and gap-fill output is emitted separately and takes no part.
        if steep_params.eligible {
            let metas: Vec<SteepWallMeta> = walls
                .iter()
                .zip(is_contour_flags.iter())
                .map(|(wall, &is_contour)| {
                    let island = wall
                        .path
                        .points
                        .first()
                        .and_then(|point| island_of(point.x as f64, point.y as f64, polygons));
                    if island.is_none() && !wall.path.points.is_empty() {
                        slicer_sdk::host::log_warn(&format!(
                            "classic-perimeters: wall has no island region_id={region_id}"
                        ));
                    }
                    SteepWallMeta {
                        is_closed: true,
                        is_contour,
                        is_outer: wall.perimeter_index == 0,
                        island: island.unwrap_or(NO_ISLAND),
                    }
                })
                .collect();
            let mut wall_refs: Vec<&mut WallLoop> = walls.iter_mut().collect();
            reorient_steep_walls(&mut wall_refs, &metas, lower_footprint, steep_params);
        }

        // Canonical overhang-wall geometric split (ticket 189): runs after the
        // steep reversal so split spans follow the closed loop's direction.
        let mut walls = if let Some(spec) = overhang_split {
            walls
                .into_iter()
                .flat_map(|wall| {
                    split_wall_loop_overhang(&wall, &lower_footprint.grown_half_nozzle, spec)
                })
                .collect::<Vec<_>>()
        } else {
            walls
        };

        // R1 (P105 AC-7): precise mode reorders inner walls before outer.
        // When precise_outer_wall is active (gated on InnerOuter), emit inner
        // walls first, then outer wall — overrides the standard InnerOuter
        // canonical order (which is outer-first).
        // OrcaSlicer PerimeterGenerator.cpp:1644
        if precise_outer_wall {
            // Split into outer and inner, emit inner first then outer.
            // Outer/inner here is the wall DEPTH (`perimeter_index == 0`), not
            // the contour/hole `loop_type`: a hole's outermost ring is also
            // depth 0 and has always belonged with the outer band in this
            // reorder before `LoopType::Hole` split contour/hole identity out.
            let mut outer_walls: Vec<slicer_ir::WallLoop> = walls
                .iter()
                .filter(|w| w.perimeter_index == 0)
                .cloned()
                .collect();
            let mut inner_walls: Vec<slicer_ir::WallLoop> = walls
                .iter()
                .filter(|w| w.perimeter_index != 0)
                .cloned()
                .collect();
            // Inner first, then outer (precise mode inner-first ordering).
            inner_walls.append(&mut outer_walls);
            for wall in inner_walls {
                output.push_wall_loop(wall)?;
            }
        } else {
            wall_sequence_reorder(&mut walls, wall_sequence, &[]);
            for wall in walls {
                output.push_wall_loop(wall)?;
            }
        }

        // ── Thin-wall detection (T-061/T-062) ──────────────────────────
        if detect_thin_wall && emit_outer && medial_axis_enabled {
            // R4 (P105): OrcaSlicer parity thin-wall min_width.
            // OrcaSlicer PerimeterGenerator.cpp:1603: min_width = nozzle_diameter()/3
            let min_width = nozzle_diameter / 3.0;
            let thick_core = opening_ex(
                polygons,
                min_width as f64,
                CoreJoin::Miter,
                self.perimeter_arc_tolerance as f64,
            );
            let thin_protrusions =
                slicer_sdk::host::clip_polygons(polygons, &thick_core, ClipOperation::Difference);
            for protrusion in &thin_protrusions {
                let axes = slicer_sdk::host::medial_axis(
                    protrusion,
                    min_width,
                    inner_wall_line_width * 2.0,
                );
                if let Err(e) = &axes {
                    slicer_sdk::host::log_warn(&format!(
                        "medial-axis-failed region={region_id} fixture=thin_wall error={e}"
                    ));
                }
                if let Ok(axes) = axes {
                    for axis in &axes {
                        if axis.points.len() < 2 {
                            continue;
                        }
                        let num_pts = axis.points.len();
                        let mut path = variable_width(axis, ExtrusionRole::ThinWall);
                        for pt in &mut path.points {
                            pt.z = z;
                        }
                        let mut flags =
                            vec![slicer_core::perimeter_utils::default_feature_flags(); num_pts];
                        for flag in &mut flags {
                            flag.is_thin_wall = true;
                        }
                        // ThinWall paths are closed loops (ExtrusionRole::is_closed_loop
                        // returns true for ThinWall).  Both the path points and the
                        // parallel feature_flags must carry the N+1 closing repeat so
                        // that feature_flags.len() == path.points.len() (docs/03 invariant).
                        slicer_sdk::close_loop(&mut path.points);
                        slicer_sdk::close_loop(&mut flags);
                        // Build widths from the (now closed) path.points to keep
                        // width_profile.widths parallel with path.points.
                        let widths = path.points.iter().map(|p| p.width).collect();
                        output.push_wall_loop(WallLoop {
                            perimeter_index: 0,
                            loop_type: LoopType::ThinWall,
                            path,
                            width_profile: WidthProfile { widths },
                            feature_flags: flags,
                            boundary_type: slicer_ir::WallBoundaryType::Interior,
                        })?;
                    }
                }
            }
        }

        // ── Gap-fill emission (T-063/T-064) ────────────────────────────
        // Gaps were collected incrementally between consecutive insets above
        // (OrcaSlicer PerimeterGenerator.cpp:1665-1670). Apply the morphological
        // width-band pre-filter (PerimeterGenerator.cpp:1924-1928) before feeding
        // the medial axis: keep only gaps whose width is in [min, max]. This both
        // matches Orca parity AND removes the sub-/super-threshold slivers that
        // were driving the RNG medial-axis (and thus non-deterministic gcode).
        if emit_inner && !gaps.is_empty() && medial_axis_enabled {
            // R4 (P105) / D-105: canonical `process_classic` gap-fill width band.
            //   min = 0.2 * min(perimeter_width, ext_perimeter_width)
            //             * (1 - INSET_OVERLAP_TOLERANCE)
            //   max = 2 * perimeter_spacing
            // INSET_OVERLAP_TOLERANCE is 0.4, declared in `libslic3r/libslic3r.h`
            // (`static constexpr double INSET_OVERLAP_TOLERANCE = 0.4;`).
            let min_gap_fill_width =
                0.2 * outer_wall_line_width.min(inner_wall_line_width) * (1.0 - 0.4_f32);
            // `perimeter_spacing` here is the hoisted rounded-cross-section spacing
            // derived from `inner_wall_line_width`, not a width average.
            let max_gap_fill_width = 2.0 * perimeter_spacing;
            // diff(open(gaps, min/2), open(gaps, max/2)) = gaps in width band [min, max].
            let opened_min = opening_ex(
                &gaps,
                (min_gap_fill_width / 2.0) as f64,
                CoreJoin::Miter,
                self.perimeter_arc_tolerance as f64,
            );
            let opened_max = offset2_ex(
                &gaps,
                -((max_gap_fill_width / 2.0) as f64),
                (max_gap_fill_width / 2.0) as f64,
                CoreJoin::Miter,
                self.perimeter_arc_tolerance as f64,
            );
            let filtered_gaps = slicer_sdk::host::clip_polygons(
                &opened_min,
                &opened_max,
                ClipOperation::Difference,
            );
            for gap in &filtered_gaps {
                // OrcaSlicer `resolution` (site 2): canonical runs
                // `ex.douglas_peucker(surface_simplify_resolution)` on each gap
                // candidate before the medial-axis pass, to avoid duplicated
                // points and speed that pass up. No union here — the gap is not
                // re-tessellated, only its ring is thinned.
                let gap =
                    &slicer_sdk::contour_resolution::douglas_peucker(gap, self.resolution_units);
                let axes =
                    slicer_sdk::host::medial_axis(gap, min_gap_fill_width, max_gap_fill_width);
                if let Err(e) = &axes {
                    slicer_sdk::host::log_warn(&format!(
                        "medial-axis-failed region={region_id} fixture=gap_fill error={e}"
                    ));
                }
                if let Ok(axes) = axes {
                    for axis in &axes {
                        if axis.points.len() < 2 {
                            continue;
                        }
                        // AC-4 segment-length filter: drop gap-fill polylines whose
                        // total length is below filter_out_gap_fill (e.g. 0.5 mm).
                        // This is a LENGTH filter, not a width threshold.
                        let total_len: f32 = axis
                            .points
                            .windows(2)
                            .map(|w| {
                                let dx = w[1].x - w[0].x;
                                let dy = w[1].y - w[0].y;
                                (dx * dx + dy * dy).sqrt()
                            })
                            .sum();
                        if total_len < filter_out_gap_fill {
                            continue;
                        }
                        let num_pts = axis.points.len();
                        let mut path = variable_width(axis, ExtrusionRole::GapFill);
                        for pt in &mut path.points {
                            pt.z = z;
                        }
                        // Neutral factor: `gap_infill_speed` feeds the host
                        // FeedrateConfig directly (wayfinder ticket 134).
                        path.speed_factor = 1.0;
                        let flags =
                            vec![slicer_core::perimeter_utils::default_feature_flags(); num_pts];
                        output.push_wall_loop(WallLoop {
                            perimeter_index: 0,
                            loop_type: LoopType::GapFill,
                            path,
                            width_profile: WidthProfile {
                                widths: axis.points.iter().map(|p| p.width).collect(),
                            },
                            feature_flags: flags,
                            boundary_type: slicer_ir::WallBoundaryType::Interior,
                        })?;
                    }
                }
            }
        }

        // Seam candidates belong to the outer wall (the shared-perimeter pass).
        //
        // Packet 108 (T-P98-SEAM): consume painted
        // `seam_enforcer`/`seam_blocker` semantics at candidate-generation
        // time. Outer-wall vertex ordering/count is preserved from the
        // original region contour (see `build_wall_flags` doc comment), so
        // per-vertex `segment_annotations` lookups by `poly_idx`/vertex-index
        // are valid against `poly.contour.points` here.
        if emit_outer {
            if let Some((_, outer_polys)) = all_wall_polygons.first() {
                for (poly_idx, poly) in outer_polys.iter().enumerate() {
                    let mut candidates = generate_sharp_corner_seam_candidates(
                        &poly.contour,
                        z,
                        seam_candidate_angle_threshold_deg,
                    );
                    let enforcer_polys =
                        seam_paint_boxes(poly_idx, poly, segment_annotations, "seam_enforcer");
                    let blocker_polys =
                        seam_paint_boxes(poly_idx, poly, segment_annotations, "seam_blocker");
                    apply_seam_paint_bias(&mut candidates, &enforcer_polys, &blocker_polys);
                    for candidate in candidates {
                        output.push_seam_candidate(candidate.position, candidate.score)?;
                    }
                }
            }
        }

        // Only the inner/infill pass owns the infill region. Canonical
        // `process_classic` insets the innermost wall *centerline* by half the
        // perimeter flow spacing and then subtracts the wall-overlap (so the
        // fill boundary lands inside the wall band by the overlap, not short
        // of it): `inset = perimeter_spacing / 2 - overlap`. Using the full
        // spacing here pushed every fill boundary half a bead inside the inner
        // wall surface, leaving a visible air gap — most obvious on bridge
        // fill, which has no sparse infill to mask it.
        if emit_inner && !current_polygons.is_empty() {
            let infill_inset = (line_width_to_spacing(inner_wall_line_width, layer_height)
                .unwrap_or(inner_wall_line_width)
                * 0.5
                - infill_wall_overlap)
                .max(0.0);
            // OrcaSlicer `resolution` (site 3): canonical simplifies the
            // innermost wall contour again before deriving the infill boundary
            // (`for (ExPolygon &ex : last) ex.simplify_p(m_scaled_resolution,
            // &pp); ExPolygons not_filled_exp = union_ex(pp);`).
            let infill_source = slicer_sdk::contour_resolution::simplify_p(
                &current_polygons,
                self.resolution_units,
            );
            let mut infill = slicer_sdk::host::offset_polygons(
                &infill_source,
                -infill_inset,
                HostJoin::Miter,
                self.perimeter_arc_tolerance,
            );
            // P94: route top fill around kept grazing walls and put the
            // dropped-wall area the top fill does not cover back into infill.
            if !one_wall_top_kept_bands.is_empty() {
                infill = difference(&infill, &one_wall_top_kept_bands);
            }
            if !one_wall_top_reclaimed.is_empty() {
                infill = union(&infill, &one_wall_top_reclaimed);
            }
            // P94 fallback (depth-0 ledge, no expansion): canonical
            // `process_classic` still fills the top sub-area from `top_fills`.
            // Widen the published wall inset with the inset top mask so the
            // partition's top bucket is non-empty there.
            if let Some(top_mask) = fallback_top_mask {
                if !top_mask.is_empty() {
                    let top_inset = (outer_wall_line_width / 2.0 + perimeter_spacing
                        - infill_wall_overlap)
                        .max(0.0);
                    let top_fill_region = slicer_sdk::host::offset_polygons(
                        top_mask,
                        -top_inset,
                        HostJoin::Miter,
                        self.perimeter_arc_tolerance,
                    );
                    if !top_fill_region.is_empty() {
                        infill = union(&infill, &top_fill_region);
                    }
                }
            }
            if !infill.is_empty() {
                output.set_infill_areas(infill)?;
            }
        } else if emit_inner && !one_wall_top_reclaimed.is_empty() {
            output.set_infill_areas(one_wall_top_reclaimed)?;
        }

        Ok(())
    }

    /// Emit `shell_count` concentric `LoopType::NonPlanarShell` wall loops for
    /// a region backed by a resolved `SurfaceGroup` (T-074b/c/d, P108).
    ///
    /// This is our own extension — absent in OrcaSlicer's classic perimeter
    /// generator — for regions whose `nonplanar_surface` resolved to a
    /// `SurfaceGroup`. Unlike [`Self::emit_walls`], this path emits no
    /// thin-wall, no gap-fill, and no infill: `shell_count` overrides the
    /// normal wall-count logic entirely, and the leftover core (if any) is
    /// left unfilled by design (a future non-planar infill module owns it).
    /// Z is passed through unchanged per vertex — this module does not
    /// compute per-vertex Z for non-planar surfaces.
    fn emit_nonplanar_shells(
        &self,
        polygons: &[ExPolygon],
        z: f32,
        shell_count: u32,
        outer_wall_line_width: f32,
        inner_wall_line_width: f32,
        layer_height: f32,
        output: &mut PerimeterOutputBuilder,
        context: &PerimeterSpatialContext,
        annotation_mode: PathAnnotationMode,
    ) -> Result<(), ModuleError> {
        // D-105 residual (packet 185): inset consecutive shells by Flow
        // *spacing* (rounded cross-section via `line_width_to_spacing`), not by
        // raw line width, matching the `emit_walls` port of canonical
        // `PerimeterGenerator::process_classic`. The first shell still insets
        // by width/2 (canonical outer-wall rule); i==1 insets by
        // 0.5*(ext_spacing + perimeter_spacing); i>=2 by perimeter_spacing. A
        // width/layer-height pair whose spacing collapses to <= 0 is a fatal
        // config error, not a silently clamped inset.
        let ext_perimeter_spacing = line_width_to_spacing(outer_wall_line_width, layer_height)
            .map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))?;
        let perimeter_spacing = line_width_to_spacing(inner_wall_line_width, layer_height)
            .map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))?;
        let ext_perimeter_spacing2 = 0.5 * (ext_perimeter_spacing + perimeter_spacing);
        let mut current_polygons = polygons.to_vec();
        for i in 0..shell_count {
            let inset_delta = if i == 0 {
                -(outer_wall_line_width / 2.0)
            } else if i == 1 {
                -ext_perimeter_spacing2
            } else {
                -perimeter_spacing
            };
            let inset_result = slicer_sdk::host::offset_polygons(
                &current_polygons,
                inset_delta,
                HostJoin::Miter,
                self.perimeter_arc_tolerance,
            );
            if inset_result.is_empty() {
                break;
            }
            let width = self.line_width_for(i, outer_wall_line_width, inner_wall_line_width);
            let role = if i == 0 {
                ExtrusionRole::OuterWall
            } else {
                ExtrusionRole::InnerWall
            };
            for poly in &inset_result {
                // Non-planar shells are an explicitly separate concern (D-3): never
                // stamp overhang_quartile here.
                let points =
                    expolygon_to_path3d_indexed(&poly.contour, z, width, context, annotation_mode);
                if points.is_empty() {
                    continue;
                }
                let num_points = points.len();
                let feature_flags =
                    vec![slicer_core::perimeter_utils::default_feature_flags(); num_points];
                output.push_wall_loop(WallLoop {
                    perimeter_index: i,
                    loop_type: LoopType::NonPlanarShell,
                    path: ExtrusionPath3D {
                        points,
                        role: role.clone(),
                        speed_factor: 1.0,
                        tool_index: None,
                        order_lock: None,
                    },
                    width_profile: WidthProfile {
                        widths: vec![width; num_points],
                    },
                    feature_flags,
                    boundary_type: slicer_ir::WallBoundaryType::Interior,
                })?;
            }
            current_polygons = inset_result;
        }
        Ok(())
    }
}

/// Minimum bounding-box extent of `ep`'s outer contour, in mm — the smaller of
/// the contour's bbox width and height.
///
/// Cheap width proxy for the `min_width_top_surface` gate (D-152). Mirrors
/// `arachne-perimeters`' `ex_polygon_min_width_mm` so both perimeter
/// generators classify a top sub-area identically.
fn ex_polygon_min_width_mm(ep: &ExPolygon) -> f32 {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in &ep.contour.points {
        let x = units_to_mm(p.x);
        let y = units_to_mm(p.y);
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (max_x - min_x).min(max_y - min_y)
}

/// Mode for the P94 `only_one_wall_top` paths inside `emit_walls`.
enum OneWallTopMode<'a> {
    /// Re-onion the non-top remainder only (canonical `split_top_surfaces`
    /// overwriting `last`).
    FallbackNonTop {
        /// Top-region mask removed before inner onioning.
        top_mask: &'a [ExPolygon],
    },
    /// Keep full-region onioning and reduce inner loops over the top region.
    ReplaceInner {
        /// Non-top sub-region from the split; `one_wall_top_region` is the
        /// outer inset region minus this.
        non_top_portion: &'a [ExPolygon],
    },
}

/// Apply the `min_width_top_surface` gate (D-152) to a `split_top_surfaces`
/// result. Shared by the pre-existing `Some(n > 0)` split path and the P94
/// replacement/fallback paths so both classify the top sub-area identically.
fn apply_min_width_top_gate(
    split: TopSurfaceSplit,
    min_width_top: f64,
    inner_wall_line_width: f32,
) -> TopSurfaceSplit {
    if min_width_top <= 0.0 {
        return split;
    }
    let (kept, dropped): (Vec<ExPolygon>, Vec<ExPolygon>) = split
        .top_portion
        .into_iter()
        .partition(|ep| (ex_polygon_min_width_mm(ep) as f64) >= min_width_top);
    let expanded = offset2_ex(
        &kept,
        -min_width_top,
        min_width_top + 0.85 * inner_wall_line_width as f64,
        CoreJoin::Miter,
        3.0,
    );
    let top_portion = if expanded.is_empty() { kept } else { expanded };
    let mut non_top_portion = split.non_top_portion;
    non_top_portion.extend(dropped);
    TopSurfaceSplit {
        top_portion,
        non_top_portion,
    }
}

/// Read `top_surface_density` opportunistically from the module ConfigView.
/// Not yet declared by the host (ticket 221); absent falls back to canonical
/// 100%.
fn config_top_surface_density_pct(config: &ConfigView) -> f64 {
    match config.get("top_surface_density") {
        Some(ConfigValue::Percent(value)) => *value,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: true,
        }) => *value,
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }) => *value,
        Some(ConfigValue::String(text)) => {
            let trimmed = text.trim();
            trimmed
                .strip_suffix('%')
                .unwrap_or(trimmed)
                .parse::<f64>()
                .unwrap_or(100.0)
        }
        _ => 100.0,
    }
}

/// Classify one closed wall ring against the top region and either keep it or
/// drop it, recording its wall band for `dropped`/`kept` accounting. Mirrors
/// canonical `process_classic`'s `reduce_over_top` lambda.
#[allow(clippy::too_many_arguments)]
fn classify_and_reduce_ring(
    ring: &Polygon,
    top_region: &[ExPolygon],
    query: &TopRegionQuery<'_>,
    perimeter_spacing_mm: f32,
    grazing_tolerance_mm: f64,
    dropped: &mut Vec<ExPolygon>,
    kept: &mut Vec<ExPolygon>,
) -> bool {
    if ring.points.is_empty() {
        return true;
    }
    match query.classify_points(&ring.points) {
        TopOverlap::None => true,
        TopOverlap::Full => {
            dropped.extend(wall_band_around_polygon(ring, perimeter_spacing_mm));
            false
        }
        TopOverlap::Partial => {
            let length = measure_centerline_length_in_region(&ring.points, top_region);
            if length < grazing_tolerance_mm {
                kept.extend(wall_band_around_polygon(ring, perimeter_spacing_mm));
                true
            } else {
                dropped.extend(wall_band_around_polygon(ring, perimeter_spacing_mm));
                false
            }
        }
    }
}

/// Narrow-island classification (T-072/T-073, P108).
///
/// An island is classified "narrow" when it is narrower than
/// `threshold_mm` everywhere (an inward-then-outward offset — a
/// morphological opening — by `threshold_mm / 2` erodes it to nothing) AND
/// its longest bounding-box dimension is at least `min_length_mm` — this
/// second condition filters out tiny slivers/noise from being misclassified
/// as genuine narrow islands, it is not an upper bound.
///
/// Loosely follows canonical OrcaSlicer `PerimeterGenerator`'s "narrow but not
/// too long" island classification, adapted to this port's own
/// `small_perimeter_threshold` / `narrow_loop_length_threshold_mm`
/// config keys (see classic-perimeters.toml).
fn classify_narrow_island(
    polygons: &[ExPolygon],
    threshold_mm: f32,
    min_length_mm: f32,
    arc_tolerance: f32,
) -> bool {
    if polygons.is_empty() {
        return false;
    }
    // Only the emptiness of the opening is consumed; `opening_is_empty` answers
    // it with the shared single erosion pass instead of materialising the
    // erode-then-dilate geometry. Exact, not an approximation — see the
    // predicate's docs in `slicer_core::polygon_ops`.
    if !opening_is_empty(
        polygons,
        (threshold_mm / 2.0) as f64,
        CoreJoin::Miter,
        arc_tolerance as f64,
    ) {
        return false;
    }
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for poly in polygons {
        for pt in &poly.contour.points {
            min_x = min_x.min(pt.x);
            max_x = max_x.max(pt.x);
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
        }
    }
    if min_x > max_x {
        return false;
    }
    let longest_dim_mm = units_to_mm(max_x - min_x).max(units_to_mm(max_y - min_y));
    longest_dim_mm >= min_length_mm
}

// Owner-local, opt-in properties for the private classic perimeter kernel
// (`ClassicPerimeters::emit_walls`). The two gates stay stacked and separate:
// `#[cfg(test)]` confines the module to test builds, and
// `#[cfg(feature = "property_testing")]` makes the properties opt-in. Neither
// form is a literal-scanner mechanism — see that file's own AC-6 note.
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_config_defaults() {
        // Declared keys (classic-perimeters.toml) seeded at their manifest
        // defaults, mirroring the production `seed_registry_defaults` step.
        let config = ConfigView::from_map(HashMap::from([
            ("wall_loops".to_string(), ConfigValue::Int(3)),
            ("outer_wall_speed".to_string(), ConfigValue::Float(30.0)),
            ("inner_wall_speed".to_string(), ConfigValue::Float(45.0)),
            (
                "perimeter_arc_tolerance".to_string(),
                ConfigValue::Float(0.0125),
            ),
            ("resolution".to_string(), ConfigValue::Float(0.01)),
        ]));
        let module = ClassicPerimeters::from_config(&config).unwrap();
        assert_eq!(module.wall_loops, 3);
        assert!(
            (module.resolution_units - 100.0).abs() < 1e-4,
            "0.01 mm at 10 000 units/mm is 100 units, got {}",
            module.resolution_units
        );
        // R2: inner_wall_line_width is now read per-invocation, not cached.
        // Verify the module still initialises without error (struct fields reduced).
        let _ = module.wall_loops_count();
    }

    // Packet 150 Step 6 (AC-5): classic-perimeters reads `nozzle_diameter`
    // (run_perimeters ~line 183, R4 thin-wall threshold) and `layer_height`
    // (run_perimeters ~line 191, step-5 bridging_flow threading) from
    // config, but classic-perimeters.toml never declared either key in
    // [config.schema.*]. The host builds every guest's ConfigView via
    // `ConfigView::from_declared` (docs/03 host-boundary enforcement),
    // which drops any key absent from the manifest schema before the guest
    // ever sees it — so both reads were permanently dead, silently falling
    // back to the line-width fallback / a hardcoded 0.2 regardless of what a
    // profile supplied. This test fails pre-Step-6 (schema sections absent)
    // and passes now that both are registered.
    #[test]
    fn nozzle_diameter_and_layer_height_are_registered_in_manifest_schema() {
        let manifest = include_str!("../classic-perimeters.toml");
        assert!(
            manifest.contains("[config.schema.nozzle_diameter]"),
            "classic-perimeters.toml must declare [config.schema.nozzle_diameter] \
             or the host's declared-key ConfigView filter drops it, making the \
             run_perimeters read permanently dead"
        );
        assert!(
            manifest.contains("[config.schema.layer_height]"),
            "classic-perimeters.toml must declare [config.schema.layer_height] \
             or the host's declared-key ConfigView filter drops it, making the \
             run_perimeters read permanently dead"
        );

        // Behavioral corroboration: once declared and bound by the host, the
        // exact read expression at run_perimeters
        // (`_config.get_float("nozzle_diameter").unwrap_or(legacy_line_width)`)
        // must honor a supplied nozzle_diameter that differs from that
        // fallback, not silently fall back to it. (Packet 184 / D-164 moved the
        // read above the two wall-width reads and swapped its fallback from
        // `inner_wall_line_width` to `legacy_line_width`, because both wall
        // widths are now `float_or_percent` keys resolved against
        // nozzle_diameter — the old fallback would have been a read cycle.)
        let legacy_line_width: f32 = 0.4;
        let mut fields = HashMap::new();
        fields.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.6));
        let config = ConfigView::from_map(fields);
        let nozzle_diameter = config
            .get_float("nozzle_diameter")
            .map(|v| v as f32)
            .unwrap_or(legacy_line_width);
        assert!(
            (nozzle_diameter - 0.6).abs() < f32::EPSILON,
            "expected supplied nozzle_diameter=0.6 to be read verbatim, got {nozzle_diameter}"
        );
        assert!(
            (nozzle_diameter - legacy_line_width).abs() > f32::EPSILON,
            "nozzle_diameter must not silently equal legacy_line_width when \
             a differing value was supplied"
        );

        // Same corroboration for layer_height (`.unwrap_or(0.2)` fallback).
        let mut layer_fields = HashMap::new();
        layer_fields.insert("layer_height".to_string(), ConfigValue::Float(0.28));
        let layer_config = ConfigView::from_map(layer_fields);
        let layer_height = layer_config
            .get_float("layer_height")
            .map(|v| v as f32)
            .unwrap_or(0.2);
        assert!(
            (layer_height - 0.28).abs() < f32::EPSILON,
            "expected supplied layer_height=0.28 to be read verbatim, got {layer_height}"
        );
    }
}
