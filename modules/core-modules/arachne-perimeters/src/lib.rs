//! Arachne perimeter generator module (M2 foundations + P112 wire-up).
//!
//! Implements `LayerModule::run_perimeters` for the `Layer::Perimeters` stage
//! by delegating to the host-service bridge
//! `slicer_sdk::host::generate_arachne_walls`, which (on native targets)
//! drives the real Arachne beading-strategy pipeline
//! (`slicer_core::arachne::pipeline::run_arachne_pipeline`) directly, and (on
//! `wasm32` guest builds) forwards the call across the WIT boundary to the
//! host, which runs the same native pipeline on the guest's behalf.
//!
//! # Honesty note (no OrcaSlicer oracle)
//!
//! This module emits real variable-width walls from the from-first-principles
//! Arachne pipeline built across packets 110-112. It does **not** claim
//! numeric parity with OrcaSlicer's `WallToolPaths`/`PerimeterGenerator` — see
//! `slicer_core::arachne::pipeline`'s own module doc comment for the honesty
//! caveats this module inherits.
//!
//! # Per-color (MMU) wall generation (P112 Step 10B)
//!
//! Painted multi-color (MMU) models do **not** need any per-color polygon
//! splitting inside this module. Splitting already happens upstream, in
//! `PrePass::PaintSegmentation` (`slicer_core::algos::paint_segmentation`):
//! each painted color becomes its own `SlicedRegion` in `SliceIR.regions`,
//! with a distinct synthesized `region_id` and a `variant_chain` entry
//! `("material", PaintValue::ToolIndex(n))`. By the time `run_perimeters` is
//! called, `regions: &[SliceRegionView]` already contains one entry per
//! paint-color cell (plus a residual/base-color region) — the same list
//! `classic-perimeters` consumes with no special-casing either (see that
//! module's own `for region in regions { output.begin_region(...); ... }`
//! loop, which never reads paint data for splitting).
//!
//! This module's loop below already mirrors that exactly: it iterates every
//! (already-split) region, calls `output.begin_region(region.object_id(),
//! *region.region_id())` before pushing that region's walls, and runs the
//! Arachne pipeline once per region's own polygon set (which may itself be
//! several disjoint islands of the *same* color — that's the "combined
//! polygon set" this emits from, not a merge across colors). Downstream, the
//! host resolves each emitted `WallLoop`'s `PrintEntity.tool_index` from
//! `SliceIR.regions[*].variant_chain` keyed by `(object_id, region_id)`
//! (`crates/slicer-runtime/src/layer_executor.rs`'s `assemble_ordered_entities`
//! / `variant_tool_by_region`, with a point-in-polygon spatial fallback) —
//! entirely independent of which perimeter generator produced the wall. So
//! per-color `T<N>` tool-change fragmentation in gcode falls out of the
//! existing per-region loop for free, with no additional plumbing required.
//!
//! The `_paint_regions: &PaintRegionLayerView` parameter itself carries no
//! usable per-color data at this stage regardless: the `#[slicer_module]`
//! macro's generated component glue
//! (`crates/slicer-macros/src/lib.rs`'s `perimeters_arm`) builds it via the
//! bare `__slicer_adapt_paint_layer` adapter with no `SliceIR`/`SupportPlanIR`
//! attached — only the `Layer::Support` arm additionally calls
//! `.with_slice_ir(...)`/`.with_support_plan(...)` before invoking the trait
//! method. So `semantics_on_layer()`/`paint_policy_for(...)` are structurally
//! empty/`DefaultEligible` here no matter what a `Layer::Perimeters` module
//! does with them. `classic-perimeters` already reflects this by leaving its
//! own `_paint` parameter unread; this module does the same, for the same
//! verified reason, rather than fabricate a read that would always be a
//! no-op in production.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::algos::top_surface_expansion::{
    clip_inner_walls_over_top, top_fill_replaces_inner_walls,
};
use slicer_core::flow::{
    bridging_flow, flow_to_width, line_width_to_spacing, resolve_overhang_flow, resolve_role_width,
    RoleWidthContext,
};
use slicer_core::perimeter_spatial::PerimeterSpatialContext;
use slicer_core::perimeter_utils::{
    apply_seam_paint_bias, build_wall_flags, generate_sharp_corner_seam_candidates, island_of,
    reorient_steep_walls, seam_paint_boxes, split_wall_loop_overhang, wall_sequence_reorder,
    LowerFootprint, OverhangWallSpec, SteepOverhangParams, SteepWallMeta, NO_ISLAND,
};
use slicer_core::polygon_ops::{
    difference_ex, offset2_ex, offset_with_miter_limit, OffsetJoinType, ORCA_DEFAULT_MITER_LIMIT,
};
use slicer_ir::{
    extrusion_line_to_extrusion_path3d, mm_to_units, units_to_mm, ConfigValue, ConfigView,
    ExPolygon, ExtrusionLine, ExtrusionRole, LoopType, Point2, Polygon, WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::ArachneParams;
use slicer_sdk::host::WallSequence;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// Arachne perimeter generator.
///
/// Holds no state. Config keys (the `BeadingStrategy` stack registered in
/// `arachne-perimeters.toml`, packet 111 T-218) are read per-invocation in
/// `run_perimeters` rather than cached here, mirroring `classic-perimeters`'
/// own R2 convention for per-object/per-layer overridable keys.
pub struct ArachnePerimeters;

/// Builds the SDK's [`ArachneParams`] mirror from `config`.
///
/// Classified config reads use `ConfigView::require_*` (packet 06): a key the
/// path reads must be present in the resolved view at its registry type, or
/// the read fails fatally via `ConfigReadError -> ModuleError`. The remaining
/// reads (keys whose fallback is a computed default rather than a literal)
/// keep `get_*` + `unwrap_or(ArachneParams::default().<field>)`, matching
/// `ArachneParams`' pipeline-default semantics.
///
/// 9 of the 13 `arachne-perimeters.toml` config keys now map onto
/// `ArachneParams` fields (packet 112, Step 9C added `min_feature_size`,
/// `min_bead_width`, and `detect_thin_wall` to the 6 wired by a prior step)
/// — the remainder (`wall_transition_length`, `wall_transition_angle`,
/// `initial_layer_min_bead_width`, `outer_wall_offset`) are registered for
/// `BeadingStrategyFactory` but not yet threaded through
/// `slicer_core::arachne::pipeline::ArachneParams`'s narrower field set (see
/// that type's own doc comment). `min_central_distance`, `dp_epsilon`, and
/// `min_width` have no corresponding manifest key at all and always take
/// their pipeline defaults.
///
/// Numeric keys tagged `unit = "units"` in the manifest (integer slicer-unit
/// space, 1 unit = 100 nm) are converted to the millimeter space
/// `ArachneParams` expects via [`units_to_mm`]; `min_length_factor` is a
/// dimensionless ratio and needs no conversion.
///
/// Shoelace signed area of a closed/open path's projected (x, y) points.
/// Positive ⇒ counter-clockwise (CCW), negative ⇒ clockwise (CW). Only the
/// SIGN matters for G1 winding normalization — magnitudes are in whatever
/// coordinate space `Point3WithWidth.x/.y` occupy (mm here), so no
/// scaling is needed.
fn signed_area_of_points(pts: &[slicer_ir::Point3WithWidth]) -> f64 {
    if pts.len() < 2 {
        return 0.0;
    }
    let points: Vec<[f64; 2]> = pts
        .iter()
        .map(|point| [f64::from(point.x), f64::from(point.y)])
        .collect();
    slicer_ir::polygon_measure::signed_area_f64(&points) * 0.5
}

/// Module-local error code for a negative flow spacing (D-162): the config's
/// wall line width is too small for its layer height. Fatal — canonical
/// `Flow::rounded_rectangle_extrusion_spacing` throws and the slice aborts.
/// Codes are module-specific per `ModuleError`'s docs; this module's codes are
/// documented in the manifest's comment block (`arachne-perimeters.toml`).
const ERR_NEGATIVE_SPACING: u32 = 1;

/// Effective contour-simplification tolerance in `Point2` units.
///
/// Canonical `PerimeterGenerator::process_arachne` computes
/// `surface_simplify_resolution = (enable_arc_fitting && !has_fuzzy_skin) ?
/// 0.2 * m_scaled_resolution : m_scaled_resolution`. Fuzzy skin lives in its
/// own module (`fuzzy-skin`) and exposes no `has_fuzzy_skin` flag to this
/// stage, so `!has_fuzzy_skin` is explicitly always true here.
/// `tolerance_units` preserves the canonical 1 µm floor clamp.
fn effective_resolution_units(config: &ConfigView) -> Result<f64, ModuleError> {
    let resolution_mm = config.require_float("resolution")? as f32;
    let enable_arc_fitting = config.get_bool("enable_arc_fitting").unwrap_or(false);
    let has_fuzzy_skin = false;
    let effective_resolution_mm = if enable_arc_fitting && !has_fuzzy_skin {
        0.2 * resolution_mm
    } else {
        resolution_mm
    };
    Ok(slicer_sdk::contour_resolution::tolerance_units(
        effective_resolution_mm,
    ))
}

#[rustfmt::skip]
fn arachne_params_from_config(
    config: &ConfigView,
    first_layer: bool,
) -> Result<ArachneParams, ModuleError> {
    let defaults = ArachneParams::default();

    // `layer_height`/`nozzle_diameter` are Z-axis-convention / physical-spec
    // keys (docs/08_coordinate_system.md): stored and read as plain mm floats,
    // never scaled units — no `units_to_mm` conversion, unlike the bead-width
    // keys below. Required reads (packet 06): the resolved view always holds
    // the seeded registry defaults (0.2mm / 0.4mm), so absence is a contract
    // violation, not a configurable fallback.
    let layer_height_mm = config.require_float("layer_height")?;
    let nozzle_diameter_mm = config.require_float("nozzle_diameter")?;

    // AC-3: feed Flow SPACING (not raw width) to the beading pipeline.
    // OrcaSlicer constructs `WallToolPaths(outline, bead_width_0, bead_width_x,
    // ...)` with bead_width_0 = ext_perimeter_spacing (the OUTER wall's
    // spacing) and bead_width_x = perimeter_spacing = the INNER wall's
    // `perimeter_flow.scaled_spacing()` (`PerimeterGenerator.cpp`). Convert the
    // raw configured line width to spacing via line_width_to_spacing (mm in, mm
    // out) BEFORE handing it to the beading strategy stack.
    //
    // Correction 2026-07-16: this comment used to say `optimal_width` "stands
    // in for OrcaSlicer's ext_perimeter_spacing" — i.e. bead_width_0, the OUTER
    // width. That is wrong, and it contradicted `ArachneParams`' own docs.
    // Canonical `BeadingStrategyFactory::makeStrategy(preferred_bead_width_outer,
    // preferred_bead_width_inner, ...)` — called as `makeStrategy(bead_width_0,
    // bead_width_x, ...)` — sets its internal `optimal_width` local to
    // `preferred_bead_width_inner` whenever `max_bead_count > 2`. So
    // `optimal_width` maps to the INNER width (`bead_width_x`), exactly as this
    // module's manifest entry for the key already recorded. The outer width is
    // `preferred_bead_width_outer` (= bead_width_0), handled separately below.
    //
    // Sourcing (D-160 Bug A): canonical derives both bead-width targets from
    // the USER's wall flows — `bead_width_x = perimeter_spacing =
    // perimeter_flow.scaled_spacing()` (the inner wall width) and
    // `bead_width_0 = ext_perimeter_spacing = ext_perimeter_flow.scaled_spacing()`
    // (the outer wall width), per `PerimeterGenerator.cpp`. This module used to
    // read two Arachne-internal knobs (`optimal_width`,
    // `preferred_bead_width_outer`, in scaled units) that nothing set, so
    // arachne output was INVARIANT to `outer_wall_line_width` /
    // `inner_wall_line_width`. Those keys are retired; the wall-width keys are
    // plain mm (no units_to_mm), same as classic-perimeters reads them.
    let width_context = RoleWidthContext {
        // Packet 185 (AC-5): the seeded `line_width` default is the auto-0
        // sentinel expanded by the host (1.125 × nozzle_diameter) before the
        // view is bound, so the required read below always resolves positive;
        // `resolve_role_width` routes zero through `auto_extrusion_width`
        // semantics on the host-expanded value.
        line_width: config.require_float("line_width")? as f32,
        nozzle_diameter: nozzle_diameter_mm as f32,
        bridge_line_width: config
            .require_abs_value("bridge_line_width", nozzle_diameter_mm)? as f32,
        initial_layer_line_width: config
            .require_abs_value("initial_layer_line_width", nozzle_diameter_mm)? as f32,
        // `outer_wall_line_width` / `inner_wall_line_width` are typed
        // `float_or_percent` with `base_key = "nozzle_diameter"` in the
        // manifest (packet 06 locked assumption): read with `require_abs_value`
        // against the nozzle base, NOT `require_float` — a percent-authored
        // value must resolve against the registry base.
        outer_wall_line_width: config
            .require_abs_value("outer_wall_line_width", nozzle_diameter_mm)? as f32,
        inner_wall_line_width: config
            .require_abs_value("inner_wall_line_width", nozzle_diameter_mm)? as f32,
        ..RoleWidthContext::default()
    };
    let optimal_width = {
        let raw_width_mm = resolve_role_width(
            ExtrusionRole::InnerWall,
            first_layer,
            false,
            &width_context,
        );
        // D-162: no fallback. A non-positive spacing is a config error
        // (canonical throws FlowErrorNegativeSpacing and aborts the slice);
        // the former `spacing <= 0 -> raw width` branch smuggled a WIDTH into
        // the SPACING-domain strategy stack.
        line_width_to_spacing(raw_width_mm, layer_height_mm as f32)
            .map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))? as f64
    };
    // AC-3 (cont'd): OrcaSlicer sets `bead_width_0 = ext_perimeter_spacing`
    // (PerimeterGenerator.cpp:2129) — the outer bead's target width fed to the
    // beading engine is ALSO the spacing value, not the raw configured width.
    // Keep the raw mm width separately (`preferred_bead_width_outer_raw`) for
    // the precise_outer_wall inset formula below, which mirrors OrcaSlicer's
    // `wall_0_inset = -(ext_perimeter_width/2 - ext_perimeter_spacing/2)` and
    // needs the true (unconverted) `ext_perimeter_width`.
    let preferred_bead_width_outer_raw = resolve_role_width(
        ExtrusionRole::OuterWall,
        first_layer,
        false,
        &width_context,
    ) as f64;
    // D-162: no fallback — see `optimal_width` above.
    let preferred_bead_width_outer =
        line_width_to_spacing(preferred_bead_width_outer_raw as f32, layer_height_mm as f32)
            .map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))? as f64;
    let max_bead_count_explicit = config.get_int("max_bead_count");
    let wall_loops = config.require_int("wall_loops")?.max(0) as u32;
    // extra_perimeters (TASK-328): per-region bonus wall count, read with the
    // value-identical expression classic-perimeters uses so the two generators
    // cannot drift on clamping/defaulting.
    let extra_perimeters = config.require_int("extra_perimeters")?.max(0) as u32;
    // OrcaSlicer has no user-facing max_bead_count; canonical
    // `WallToolPaths::generate` (`WallToolPaths.cpp`) always computes it as
    // `max_bead_count = 2 * inset_count` and it is therefore ALWAYS EVEN.
    // `LimitedBeadingStrategy` warns on an odd cap and its odd-center `compute`
    // branch dumps the entire surplus region thickness into a single wide centre
    // bead — up to ~12 mm on a benchy hull's thick medial spine (the D4 taper
    // over-extrusion, surfaced once D5 made those non-central peaks emit).
    // Canonical `process_arachne` (`PerimeterGenerator.cpp`) passes
    // `WallToolPaths(..., coord_t(loop_number + 1), ...)` with
    // `loop_number = wall_loops + extra_perimeters - 1`, so `inset_count`
    // is `wall_loops + extra_perimeters`. A zero/absent max_bead_count therefore
    // means "auto-derive `2 * (wall_loops + extra_perimeters)`" (even, and —
    // unlike a fixed manifest default — actually tracks both keys). A positive
    // value is an explicit advanced override (e.g. the `max_bead_count_cap`
    // parity fixture) and is honoured verbatim.
    let max_bead_count = match max_bead_count_explicit {
        Some(v) if v > 0 => v as u32,
        _ => (2 * (wall_loops + extra_perimeters)).max(1),
    };
    let distribution_count = config
        .get_int("wall_distribution_count")
        .map(|v| v as u32)
        .unwrap_or(defaults.distribution_count);
    let transition_filter_dist = config
        .get_float("wall_transition_filter_deviation")
        .map(|v| units_to_mm(v as i64) as f64)
        .unwrap_or(defaults.transition_filter_dist);
    let min_length_factor = config
        .get_float("min_length_factor")
        .unwrap_or(defaults.min_length_factor);
    // `min_feature_size` is now `percent` (packet 150, D-104h): resolve via
    // get_abs_value against nozzle_diameter (mm), which returns an
    // already-absolute mm value directly (no units_to_mm needed) — matches
    // the old get_float+units_to_mm result unit (mm) for the same 25%-of-0.4mm
    // default (25% * 0.4mm = 0.1mm == units_to_mm(1000)).
    let min_feature_size = config
        .get_abs_value("min_feature_size", nozzle_diameter_mm)
        .unwrap_or(defaults.min_feature_size);
    // `min_bead_width` is canonical `coPercent` of the nozzle diameter
    // (default 85%), resolved like `min_feature_size`.
    let min_bead_width = config
        .get_abs_value("min_bead_width", nozzle_diameter_mm)
        .unwrap_or(defaults.min_bead_width);
    let print_thin_walls = config
        .get_bool("detect_thin_wall")
        .unwrap_or(defaults.print_thin_walls);

    // The three closure-parity keys below now have SDK mirror fields. The
    // four legacy keys (wall_transition_length, wall_transition_angle,
    // initial_layer_min_bead_width, outer_wall_offset) are still registered in
    // the manifest and validated by reading them, but the SDK mirror has not
    // yet grown fields for them, so their values are read and discarded here.
    {
        let min_central_distance = config.get_float("min_central_distance").map(|v| units_to_mm(v as i64) as f64).unwrap_or(defaults.min_central_distance);
        let min_width = config.get_float("min_width").map(|v| units_to_mm(v as i64) as f64).unwrap_or(defaults.min_width);

        // `wall_transition_length` is now `percent` (packet 150, D-104h): resolve
        // via get_abs_value against nozzle_diameter (mm) — already-absolute mm,
        // matching the old get_float+units_to_mm result unit (mm) for the same
        // 100%-of-0.4mm default.
        let wall_transition_length = config.get_abs_value("wall_transition_length", nozzle_diameter_mm).unwrap_or(defaults.wall_transition_length);
        let wall_transition_angle = config.get_float("wall_transition_angle").map(|v| v.to_radians()).unwrap_or(defaults.wall_transition_angle);
        let initial_layer_min_bead_width = config.get_float("initial_layer_min_bead_width").map(|v| units_to_mm(v as i64) as f64).unwrap_or(defaults.initial_layer_min_bead_width);

        // Precise outer wall (packet 148, Step 6; corrected packet 150, Step
        // 4): mirrors OrcaSlicer's `PerimeterGenerator.cpp:2146-2158`
        // `apply_precise_outer_wall = precise_outer_wall && wall_sequence ==
        // InnerOuter` gate, and `wall_0_inset = -(ext_perimeter_width/2 -
        // ext_perimeter_spacing/2)` when the gate is satisfied (else 0).
        // `preferred_bead_width_outer` stands in for upstream's
        // `ext_perimeter_width` (it is this pipeline's own dedicated
        // "outermost bead" width field, per its own doc comment). BOTH terms
        // of the inset must derive from the SAME outer/external flow
        // (`ext_perimeter_width` / `ext_perimeter_spacing`), not the general
        // wall's `optimal_width` — so this pairs `preferred_bead_width_outer_raw`
        // (the true unconverted `ext_perimeter_width`) with
        // `preferred_bead_width_outer` (its own spacing, computed above via
        // `line_width_to_spacing`, mirroring `ext_perimeter_spacing`),
        // matching `wall_0_inset = -(ext_perimeter_width/2 -
        // ext_perimeter_spacing/2)` exactly. (Packet 150 Step 4 first wired
        // this to `optimal_width` — the general/inner wall's spacing — which
        // was wrong: it mixed the outer wall's raw width with a different
        // wall's spacing.)
        // `outer_wall_offset` remains directly overridable via its own
        // registered config key (read above pre-gate as the base/manual
        // value) when the precise-outer-wall gate does not apply, preserving
        // that key's own independent meaning.
        let manual_outer_wall_offset = config.get_float("outer_wall_offset").map(|v| units_to_mm(v as i64) as f64).unwrap_or(defaults.outer_wall_offset);
        let precise_outer_wall = config.require_bool("precise_outer_wall")?;
        // Required read (packet 06): the resolved view always carries the
        // seeded `wall_sequence` default "InnerOuter", so the previous
        // `.map(|s| s == "InnerOuter").unwrap_or(true)` fallback becomes a
        // hard requirement on the key.
        let wall_sequence_is_inner_outer = config.require_string("wall_sequence")? == "InnerOuter";
        let outer_wall_offset = if precise_outer_wall && wall_sequence_is_inner_outer {
            -((preferred_bead_width_outer_raw / 2.0) - (preferred_bead_width_outer / 2.0))
        } else {
            manual_outer_wall_offset
        };

        // G9 (packet 151, Step 5): OrcaSlicer coFloat keys
        // wall_maximum_resolution / wall_maximum_deviation REPLACE
        // meshfix_maximum_resolution / meshfix_maximum_deviation for the Arachne
        // wall simplification tolerances (WallToolPaths.cpp:487-503,702-719).
        // Values are plain mm (config key units); square directly into mm². NO
        // coordinate ÷100 — these are mm-based scalar tolerances, not toolpath
        // coordinates (Orca research: REPLACE, not min()/merge).
        let smallest_line_segment_squared = config
            .get_float("wall_maximum_resolution")
            .map(|v| v * v)
            .unwrap_or(defaults.smallest_line_segment_squared);
        let allowed_error_distance_squared = config
            .get_float("wall_maximum_deviation")
            .map(|v| v * v)
            .unwrap_or(defaults.allowed_error_distance_squared);
        // The third tolerance (meshfix_maximum_extrusion_area_deviation) is a
        // distinct parameter unrelated to the resolution/deviation pair; the
        // packet does not touch it, so it keeps its pipeline default.
        let maximum_extrusion_area_deviation = defaults.maximum_extrusion_area_deviation;

        Ok(ArachneParams {
            optimal_width,
            preferred_bead_width_outer,
            max_bead_count,
            distribution_count,
            transition_filter_dist,
            min_length_factor,
            min_feature_size,
            min_bead_width,
            layer_height: layer_height_mm,
            print_thin_walls,
            min_central_distance,
            min_width,
            wall_transition_length,
            wall_transition_angle,
            initial_layer_min_bead_width,
            outer_wall_offset,
            is_initial_layer: false,
            is_bottom_layer: false,
            is_topmost_layer: false,
            smallest_line_segment_squared,
            allowed_error_distance_squared,
            maximum_extrusion_area_deviation,
            wall_sequence: WallSequence::InnerOuter,
        })
    }
}

/// Classifies a single [`slicer_ir::ExtrusionLine`] into its `(role,
/// loop_type)` pair.
///
/// Canonical `PerimeterGenerator.cpp::traverse_extrusions` sets the role from
/// `inset_idx` alone: `erExternalPerimeter` for inset 0, `erPerimeter`
/// otherwise. `is_odd` is structural (the centre bead of an odd bead count, an
/// open line) and never makes a line gap fill, so odd lines keep their wall
/// role here too. Mapping deeper odd lines to `GapFill` (the former behaviour)
/// printed real walls with gap-fill role and flow.
///
/// One PnP refinement remains (packet 148, AC-2): an `is_odd` line at
/// `inset_idx == 0` with `print_thin_walls` enabled is the single widened
/// centre-line bead `WideningBeadingStrategy` produces for a region thinner
/// than one bead. Canonical prints it as `erExternalPerimeter` like any inset-0
/// line; `LoopType::ThinWall` / `ExtrusionRole::ThinWall` is PnP's IR-level
/// label for that same bead, so downstream consumers (feature-flag/report
/// tooling) can tell a widened thin region from an ordinary outer wall.
fn classify_line(
    line: &slicer_ir::ExtrusionLine,
    print_thin_walls: bool,
) -> (ExtrusionRole, LoopType) {
    if line.is_odd && line.inset_idx == 0 && print_thin_walls {
        (ExtrusionRole::ThinWall, LoopType::ThinWall)
    } else if line.inset_idx == 0 {
        (ExtrusionRole::OuterWall, LoopType::Outer)
    } else {
        (ExtrusionRole::InnerWall, LoopType::Inner)
    }
}

/// Build steep-overhang metadata for each wall from its raw `is_contour`
/// class and first-path-point island lookup.
fn steep_metas_for_walls(
    walls: &[WallLoop],
    is_contour_flags: &[bool],
    region: &SliceRegionView,
) -> Vec<SteepWallMeta> {
    walls
        .iter()
        .enumerate()
        .map(|(index, wall)| {
            let is_contour = is_contour_flags.get(index).copied().unwrap_or(false);
            let island = wall
                .path
                .points
                .first()
                .and_then(|point| island_of(point.x as f64, point.y as f64, region.polygons()));
            if island.is_none() && !wall.path.points.is_empty() {
                slicer_sdk::host::log_warn(&format!(
                    "arachne-perimeters: wall has no island object_id={} region_id={}",
                    region.object_id(),
                    region.region_id()
                ));
            }
            SteepWallMeta {
                is_closed: wall.path.is_closed(),
                is_contour,
                is_outer: wall.perimeter_index == 0,
                island: island.unwrap_or(NO_ISLAND),
            }
        })
        .collect()
}

/// Detect steep overhang classes across every wall of a call set and reverse
/// the steep closed loops in place. Returns immediately when the feature is
/// not eligible, keeping the default path inert.
fn reorient_steep_wall_groups(
    groups: &mut [(&mut Vec<WallLoop>, &[bool])],
    region: &SliceRegionView,
    lower: &LowerFootprint,
    params: &SteepOverhangParams,
    overhang_split: Option<&OverhangWallSpec>,
) {
    if params.eligible {
        let metas: Vec<SteepWallMeta> = groups
            .iter()
            .flat_map(|(walls, flags)| steep_metas_for_walls(walls, flags, region))
            .collect();
        let mut wall_refs: Vec<&mut WallLoop> = groups
            .iter_mut()
            .flat_map(|(walls, _)| walls.iter_mut())
            .collect();
        reorient_steep_walls(&mut wall_refs, &metas, lower, params);
    }
    // Canonical overhang-wall geometric split (ticket 189): runs after the
    // steep reversal so the split spans follow the closed loop's direction.
    if let Some(spec) = overhang_split {
        for (walls, _) in groups.iter_mut() {
            let old = std::mem::take(*walls);
            let mut split = Vec::with_capacity(old.len());
            for wall in old {
                split.extend(split_wall_loop_overhang(
                    &wall,
                    &lower.grown_half_nozzle,
                    spec,
                ));
            }
            **walls = split;
        }
    }
}

/// Whether a wall is an outermost ring (depth 0) of either boundary kind.
/// Before `LoopType::Hole` split contour/hole identity out, a hole's outermost
/// ring was `LoopType::Outer`; this keeps the orientation-normalization
/// heuristic's behaviour unchanged while using `perimeter_index` for depth.
fn is_outermost_ring(wall: &WallLoop) -> bool {
    wall.loop_type == LoopType::Outer
        || (wall.loop_type == LoopType::Hole && wall.perimeter_index == 0)
}

fn commit_wall_sequence(walls: &mut Vec<WallLoop>, sequence: WallSequence) {
    if walls.len() <= 1 {
        return;
    }

    // The finalized Arachne lines carry path order, but the native and WIT
    // paths may expose the same region in opposite orientation. Normalize that
    // orientation from wall identity, never from perimeter_index. This keeps
    // each region's committed batch intact, so a later region can never be
    // pulled ahead merely because its outer index is smaller.
    let outer_at_front = walls.first().is_some_and(is_outermost_ring);
    let outer_at_back = walls.last().is_some_and(is_outermost_ring);
    match sequence {
        WallSequence::InnerOuter if outer_at_back && !outer_at_front => walls.reverse(),
        WallSequence::OuterInner if outer_at_front && !outer_at_back => walls.reverse(),
        WallSequence::InnerOuterInner => {
            if outer_at_back && !outer_at_front {
                walls.reverse();
            }
            wall_sequence_reorder(walls, sequence, &[]);
        }
        _ => {}
    }
}

#[slicer_module]
impl LayerModule for ArachnePerimeters {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    /// `_paint_regions` is intentionally unread — see this module's top-level
    /// doc comment ("Per-color (MMU) wall generation", P112 Step 10B) for why:
    /// it carries no `SliceIR`/`SupportPlanIR` enrichment at the
    /// `Layer::Perimeters` stage (only `Layer::Support` gets that), and
    /// per-color fragmentation is already achieved by iterating the
    /// pre-split `regions` list below — exactly mirroring
    /// `classic-perimeters`' own (also paint-data-unread) loop. Runs the
    /// pipeline once per region's own combined polygon set (that region's
    /// possibly-multiple same-color islands, NOT a merge across colors —
    /// each paint color already arrived as its own region).
    fn run_perimeters(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        _paint_regions: &PaintRegionLayerView,
        output: &mut PerimeterOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let mut params = arachne_params_from_config(config, layer_index == 0)?;
        // nozzle_diameter/layer_height (packet 150 step 5): read here (mm,
        // same config keys + seeded defaults as arachne_params_from_config's
        // own local reads) so the thick_bridges round-cross-section formula
        // below has the physical-spec inputs it needs; ArachneParams does not
        // carry them back out of that function.
        let nozzle_diameter_mm = config.require_float("nozzle_diameter")? as f32;
        let layer_height_mm = config.require_float("layer_height")? as f32;
        let bridge_line_width_mm =
            config.require_abs_value("bridge_line_width", nozzle_diameter_mm as f64)? as f32;
        let width_context = RoleWidthContext {
            line_width: config.require_float("line_width")? as f32,
            nozzle_diameter: nozzle_diameter_mm,
            bridge_line_width: bridge_line_width_mm,
            initial_layer_line_width: config
                .require_abs_value("initial_layer_line_width", nozzle_diameter_mm as f64)?
                as f32,
            outer_wall_line_width: config
                .require_abs_value("outer_wall_line_width", nozzle_diameter_mm as f64)?
                as f32,
            inner_wall_line_width: config
                .require_abs_value("inner_wall_line_width", nozzle_diameter_mm as f64)?
                as f32,
            ..RoleWidthContext::default()
        };
        let base_polygon_width = resolve_role_width(
            ExtrusionRole::InnerWall,
            layer_index == 0,
            false,
            &width_context,
        );
        // OrcaSlicer `resolution`: canonical's `m_scaled_resolution`, read from
        // the print config and clamped to its 1 µm floor. Converted to `Point2`
        // units by the shared helper, never copied across the scale change.
        let resolution_units = effective_resolution_units(config)?;
        // is_bottom_layer keys the classic "first/last layer" threshold (layer 0
        // in object coordinates). PnP historically folded this into
        // is_initial_layer; both flags are kept distinct so downstream flag
        // derivation (is_top_or_bottom_layer = is_bottom_layer ||
        // is_topmost_layer, G10) can be wired later — and both fire on layer 0.
        // Canonical `process_arachne` (`PerimeterGenerator.cpp`) sets
        // `is_bottom_layer = (this->layer_id == object_config->raft_layers)` —
        // the first *printed* layer, which is 0 only when no raft is configured.
        // PnP's equivalent of canonical `raft_layers` is `support_raft_layers`
        // (same semantics, same default 0), declared in this manifest so the
        // read is live rather than dropped by `ConfigView::from_declared`.
        let raft_layers = config.require_int("support_raft_layers")?.max(0) as u32;
        let is_bottom_layer = layer_index == raft_layers;
        params.is_initial_layer = layer_index == 0;
        params.is_bottom_layer = is_bottom_layer;
        let wall_sequence = config.require_string("wall_sequence")?;
        params.wall_sequence = match wall_sequence {
            "OuterInner" => WallSequence::OuterInner,
            "InnerOuterInner" => WallSequence::InnerOuterInner,
            _ => WallSequence::InnerOuter,
        };
        // Orca enables sandwich ordering only after the first layer. The
        // pipeline has already produced the finalized region order; this is
        // the sole module-side commit-time sequence adjustment.
        let sequence = if params.wall_sequence == WallSequence::InnerOuterInner && layer_index == 0
        {
            WallSequence::InnerOuter
        } else {
            params.wall_sequence
        };

        // only_one_wall_top (G3 part 1): the config key round-trips correctly
        // and is now CONSUMED (deferred behavior begins here). When set
        // and the region is the topmost shell (top_shell_index == Some(0) in the
        // PnP IR — Orca's upper_slices == nullptr), the wall stack is collapsed
        // to a single wall (OrcaSlicer PerimeterGenerator.cpp:2140-2144 forces
        // loop_number = 0 on the topmost layer). The actual clamp to one emitted
        // wall happens per-region inside the region loop below, because
        // topmost-ness is region metadata, not a layer-wide property.
        let only_one_wall_top = config.require_bool("only_one_wall_top")?;

        // wall_direction (packet 151, Step 2 / G1): OrcaSlicer coEnum
        // wall_direction (PrintConfig.cpp:2188-2198, default CounterClockwise)
        // forces contour (ExteriorSurface) winding CCW or CW via
        // make_counter_clockwise/make_clockwise (PerimeterGenerator.cpp:527-545),
        // holes always opposite. Required read (packet 06): the seeded default
        // "counter_clockwise" guarantees the prior default winding, so absence
        // from the resolved view is a contract violation rather than a
        // fallback case.
        let wall_direction = config.require_string("wall_direction")?;
        let contour_should_be_ccw = wall_direction != "clockwise";

        // alternate_extra_wall (T-149 AC-3): OrcaSlicer adds
        // one extra wall loop on every second (0-indexed-odd) layer by
        // incrementing `loop_number` before constructing `WallToolPaths`
        // (`PrintConfig.cpp:5059-5066`; `WallToolPaths(..., loop_number + 1,
        // ...)` with `max_bead_count = 2 * inset_count` inside the
        // beading-strategy factory). Skipped when `spiral_vase` is on (a
        // spiral print has no discrete wall stack to alternate) or
        // `sparse_infill_density <= 0.0` (a solid/no-infill part has no
        // interior room to grow an extra wall into). Applied here as a
        // post-construction bump to `params.max_bead_count` — the
        // beading-stack's own input cap, not a post-hoc wall-count mutation
        // downstream of it, mirroring how `params.is_initial_layer` is set
        // just above (this function has no access to `layer_index`).
        let alternate_extra_wall = config.require_bool("alternate_extra_wall")?;
        // Canonical `spiral_mode` (host key, default false; legacy
        // `spiral_vase` resolves through CONFIG_KEY_ALIASES). Absent in a
        // direct ConfigView fixture means the host default false.
        let spiral_mode = config.get_bool("spiral_mode").unwrap_or(false);
        let sparse_infill_density = config.require_float("sparse_infill_density")?;
        if alternate_extra_wall
            && layer_index % 2 == 1
            && !spiral_mode
            && sparse_infill_density > 0.0
        {
            // Empirically measured (see alternate_extra_wall_tdd.rs's module
            // doc comment): `LimitedBeadingStrategy` inserts a symmetric
            // sentinel pair that `remove_small_lines` filters as zero-width
            // (beading/limited.rs's own doc comment), so the emitted wall
            // count for an even `max_bead_count` is `max_bead_count / 2`; a
            // `+1` bump does not reliably cross that /2 floor into an extra
            // emitted wall, but `+2` does (same parity class, +1 emitted
            // wall) — matching OrcaSlicer's own `max_bead_count = 2 *
            // inset_count` relation (one extra `inset_count` step == two
            // `max_bead_count` units).
            params.max_bead_count += 2;
        }

        // only_one_wall_first_layer (packet 151, Step 3 / G2): OrcaSlicer
        // coBool key only_one_wall_first_layer forces a single perimeter wall on
        // the first layer by setting `loop_number = 0` before constructing
        // `WallToolPaths` (PerimeterGenerator.cpp:2137-2139). We achieve the
        // same effect by clamping `max_bead_count` to 2 (one wall == two beads
        // in the OverhangRestricted / LimitedBeadingStrategy logic). Placed
        // after the `alternate_extra_wall` block above so the clamp wins.
        //
        // The gate is `is_bottom_layer` alone, matching canonical's
        // `if (is_bottom_layer && only_one_wall_first_layer) loop_number = 0;`.
        // The former `params.is_initial_layer ||` disjunct was a PnP addition:
        // with no raft the two flags are identical (both `layer_index == 0`), so
        // dropping it is a no-op there, but with a raft it would have re-fired
        // the clamp on the raft's own first layer instead of the object's.
        let only_one_wall_first_layer = config.require_bool("only_one_wall_first_layer")?;
        if only_one_wall_first_layer && is_bottom_layer {
            params.max_bead_count = 2;
        }

        // G7 (packet 151, Step 4; completed by packet 55): overhang-reverse
        // winding. OrcaSlicer `overhang_reverse` flips the print direction of
        // wall loops in a steep island class on odd layers above the raft
        // (`traverse_extrusions`/`reorient_perimeters` in
        // `PerimeterGenerator.cpp`). All four keys are required reads
        // (packet 06): the resolved view carries the seeded defaults
        // (detect_overhang_wall=true, overhang_reverse=false,
        // overhang_reverse_internal_only=false, overhang_reverse_threshold=50%).
        let detect_overhang_wall = config.require_bool("detect_overhang_wall")?;
        let overhang_reverse = config.require_bool("overhang_reverse")?;
        let overhang_reverse_internal_only =
            config.require_bool("overhang_reverse_internal_only")?;
        // `overhang_reverse_threshold` is `float_or_percent` resolved per
        // extrusion width inside the shared primitive, so keep the raw
        // magnitude and percent bit instead of resolving against one base.
        let (threshold_value, threshold_is_percent) =
            slicer_sdk::config_resolution::require_float_or_percent(
                config,
                "overhang_reverse_threshold",
            )?;
        let steep_params = SteepOverhangParams {
            eligible: overhang_reverse && layer_index % 2 == 1 && layer_index > raft_layers,
            detect_overhang_wall,
            internal_only: overhang_reverse_internal_only,
            threshold_value,
            threshold_is_percent,
            nozzle_diameter_mm: nozzle_diameter_mm as f64,
            second_arm: true,
            bbox_growth_units: 0,
        };

        // bridge_flow / thick_bridges (packet 149, D4/D-104g): read once per
        // invocation, applied per-vertex below wherever is_bridge is true.
        let bridge_flow_ratio = config.require_float("bridge_flow")? as f32;
        let thick_bridges = config.require_bool("thick_bridges")?;
        let overhang_flow = resolve_overhang_flow(
            bridge_flow_ratio,
            thick_bridges,
            nozzle_diameter_mm,
            bridge_line_width_mm,
            base_polygon_width,
            layer_height_mm,
        );
        let overhang_spec = OverhangWallSpec::Arachne {
            flow: overhang_flow,
            layer_height_mm,
        };

        // Consume-only-when-read (t20): the per-vertex overhang stamps are
        // read only by overhang-classifier-default, and only when its own
        // liveness predicate holds. Read the same predicate here so this
        // per-layer producer skips both spatial query loops when nobody reads
        // them; when live, the exact same stamps as before are produced.
        let overhang_annotations_consumed =
            slicer_sdk::config_predicates::overhang_distances_consumed_or_inactive(config);

        // Per-color (MMU) wiring (P112 Step 10B): `regions` already contains
        // one entry per paint-color cell (see PrePass::PaintSegmentation) plus
        // any residual base-color region — no per-tool grouping/splitting is
        // needed here. `begin_region` below tags each pushed WallLoop with its
        // region's (object_id, region_id) origin, which the host resolves to
        // a tool_index via `SliceIR.regions[*].variant_chain`
        // (`layer_executor.rs::assemble_ordered_entities`), independent of
        // this loop — so single-region (unpainted) and multi-region (painted)
        // inputs are handled by the exact same code path below.
        // Base bead cap after the first-layer / alternate-extra-wall clamps
        // above; captured once so the per-region topmost clamp below can reset
        // to it for non-topmost regions (a topmost region in a mixed layer must
        // not clamp its siblings).
        let base_max_bead_count = params.max_bead_count;
        for region in regions {
            // G3 part 1: a single wall on the topmost shell when only_one_wall_top
            // is enabled. top_shell_index == Some(0) marks the exposed top
            // (Orca's upper_slices == nullptr); PerimeterGenerator.cpp:2140-2144
            // forces loop_number = 0 there, which we render as a single emitted
            // wall (max_bead_count clamped to 2 == one wall, mirroring
            // only_one_wall_first_layer). Per-region because topmost-ness is
            // region metadata.
            let top_fill = region.top_solid_fill();
            let is_topmost_layer = region.top_shell_index() == Some(0)
                && (top_fill.is_empty() || difference_ex(region.polygons(), top_fill).is_empty());
            params.is_topmost_layer = is_topmost_layer;
            if only_one_wall_top && is_topmost_layer {
                params.max_bead_count = 2;
            } else {
                params.max_bead_count = base_max_bead_count;
            }
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            let polygons = region.polygons();
            if polygons.is_empty() {
                continue;
            }
            // Canonical `process_arachne` pre-shrinks the OUTLINE FED TO
            // `WallToolPaths` (`last = offset_ex(surface.expolygon, ...)`),
            // not the region's identity. The shrink therefore applies only to
            // the wall-generation input below; seam candidates and paint
            // reprojection keep comparing against the original outline.
            //
            //     last = offset_ex(surface.expolygon,
            //              apply_precise_outer_wall
            //                ? -float(ext_perimeter_width - ext_perimeter_spacing)
            //                : -float(ext_perimeter_width / 2. - ext_perimeter_spacing / 2.));
            //
            // `apply_precise_outer_wall = precise_outer_wall &&
            // wall_sequence == InnerOuter`. PnP's spacing conversion
            // satisfies `raw_width - spacing == layer_height * (1 - PI/4)`
            // exactly, so each side loses that bump under the precise gate
            // and half of it otherwise. Both keys are required reads
            // (packet 06): `arachne_params_from_config` above already fails
            // fatally when either is absent, so re-reading them here cannot
            // mask a missing key.
            let precise_outer_wall_for_shrink = config.require_bool("precise_outer_wall")?;
            let wall_sequence_is_inner_outer_for_shrink =
                config.require_string("wall_sequence")? == "InnerOuter";
            let apply_precise_outer_wall =
                precise_outer_wall_for_shrink && wall_sequence_is_inner_outer_for_shrink;
            let rounded_rectangle_bump =
                layer_height_mm as f64 * (1.0 - std::f64::consts::FRAC_PI_4);
            let shrink_mm = if apply_precise_outer_wall {
                rounded_rectangle_bump
            } else {
                rounded_rectangle_bump / 2.0
            };
            let shrunk_storage: Vec<ExPolygon>;
            // OrcaSlicer `resolution` (site 1, arachne path): canonical
            // simplifies the surface inside the pre-shrink offset —
            // `last = offset_ex(surface.expolygon.simplify_p(surface_simplify_resolution), ...)`
            // — so the simplification applies to the outline fed to
            // `WallToolPaths`, not to the region identity (seam candidates and
            // paint reprojection below keep the raw outline).
            let simplified_outline =
                slicer_sdk::contour_resolution::simplify_p(polygons, resolution_units);
            let wall_outline: &[ExPolygon] = if shrink_mm > 0.0 {
                // `offset_with_miter_limit` (not the bare `offset`) because
                // canonical's `offset_ex(surface.expolygon, -d)` runs with
                // OrcaSlicer's `DefaultMiterLimit = 3.` (`ClipperUtils.hpp`),
                // while PnP's plain `offset` keeps Clipper2's 2.0. The two
                // agree on convex corners and differ on the sharp concave
                // notches in the benchy's engraved stern text.
                shrunk_storage = offset_with_miter_limit(
                    &simplified_outline,
                    -shrink_mm as f32,
                    OffsetJoinType::Miter,
                    ORCA_DEFAULT_MITER_LIMIT as f32,
                    0.0,
                );
                if shrunk_storage.is_empty() {
                    continue;
                }
                &shrunk_storage
            } else {
                &simplified_outline
            };
            let z = region.z();
            let split_overhang_wall = detect_overhang_wall
                && layer_index > raft_layers
                && !region.overhang_areas().is_empty();
            let lower_footprint = if steep_params.eligible || split_overhang_wall {
                LowerFootprint::new(
                    region.prev_layer_boundary(),
                    !region.overhang_areas().is_empty(),
                    nozzle_diameter_mm as f64,
                )
            } else {
                // Feature off / ineligible layer: skip the union + offset work
                // entirely; `reorient_steep_wall_groups` returns immediately.
                LowerFootprint::new(&[], false, nozzle_diameter_mm as f64)
            };
            let overhang_split = split_overhang_wall.then_some(&overhang_spec);
            let spatial_context = PerimeterSpatialContext::new(
                region.prev_layer_boundary(),
                region.overhang_band_width_mm(),
                region.bridge_areas(),
            );

            // G3 part 2: non-topmost region with a top sub-area. When
            // `only_one_wall_top` is enabled, the region is NOT the exposed top
            // shell (`top_shell_index != Some(0)`, i.e. Orca's
            // `upper_slices != nullptr`), AND the host supplied a top-region
            // polygon, run the second `WallToolPaths` pass over the non-top
            // remainder and merge it with the single top-area wall. The top-area
            // source is `top_solid_fill` (PnP's precomputed top-region polygon);
            // see `D-152-TOP-AREA-SOURCE` for the divergence from Orca's
            // `diff_ex(infill_contour, upper_slices_clipped)`.
            // The top sub-area is the EXPOSED seed only. The host's shrinking
            // shell shadow keeps the covered interior inside `top_solid_fill`
            // on deeper shell layers and records that part in
            // `internal_solid_fill`, so `top_solid_fill` alone is the whole
            // interior there and the second pass walled the entire region as
            // "top" (one wall, then a sliver remainder that failed
            // preprocessing and took every wall with it — SchemaBridgeMap
            // ticket 19, R1). Canonical derives the top area from
            // `upper_slices`, i.e. exposure, which is exactly this difference.
            let exposed_top: Vec<ExPolygon> = if only_one_wall_top && !is_topmost_layer {
                difference_ex(region.top_solid_fill(), region.internal_solid_fill())
            } else {
                Vec::new()
            };
            if only_one_wall_top && !is_topmost_layer && !exposed_top.is_empty() {
                self.emit_only_one_wall_top_second_pass(
                    region,
                    // Canonical threads the SHRUNK outline (`last` / `last_p`)
                    // into every `WallToolPaths` construction, including both
                    // passes of the one-wall-top path — the shrink is a
                    // property of the outline, not of one pass.
                    wall_outline,
                    // Paint reprojection keeps the region's identity outline,
                    // exactly as the single-pass path below does.
                    polygons,
                    &exposed_top,
                    z,
                    &params,
                    base_max_bead_count,
                    config,
                    contour_should_be_ccw,
                    &lower_footprint,
                    &steep_params,
                    overhang_split,
                    layer_height_mm,
                    nozzle_diameter_mm,
                    bridge_flow_ratio,
                    thick_bridges,
                    &spatial_context,
                    overhang_annotations_consumed,
                    output,
                )?;
                continue;
            }

            let (lines, inner_contour) =
                match slicer_sdk::host::generate_arachne_walls(wall_outline, &params) {
                    Ok(result) => result,
                    Err(e) => {
                        // A single region's geometry failing the pipeline (e.g.
                        // preprocessing reduces it to nothing) must not abort
                        // perimeter generation for every other region on this
                        // layer — log and move on, mirroring classic-perimeters'
                        // own permissive handling of medial-axis failures.
                        slicer_sdk::host::log_warn(&format!(
                            "arachne-perimeters: generate_arachne_walls failed for region \
                             object_id={} region_id={}: {e}",
                            region.object_id(),
                            region.region_id()
                        ));
                        continue;
                    }
                };

            // Walls are built from the Arachne `ExtrusionLine`s via `build_walls`
            // (the same path the G3 part-2 second pass uses). The immutable
            // spatial context above is shared by this pass and any second pass;
            // the region slices retained in `build_walls` only preserve the
            // existing empty-data gates.
            let (mut walls, is_contour_flags) = self.build_walls(
                &lines,
                region,
                z,
                polygons,
                &params,
                contour_should_be_ccw,
                layer_height_mm,
                nozzle_diameter_mm,
                bridge_flow_ratio,
                thick_bridges,
                &spatial_context,
                overhang_annotations_consumed,
            )?;
            reorient_steep_wall_groups(
                &mut [(&mut walls, is_contour_flags.as_slice())],
                region,
                &lower_footprint,
                &steep_params,
                overhang_split,
            );
            commit_wall_sequence(&mut walls, sequence);
            for wall in walls {
                output.push_wall_loop(wall)?;
            }
            // AC-6 (packet 148): sharp-corner seam candidates, once per
            // region polygon (island), against each input polygon's outer
            // contour (units-space `slicer_ir::Polygon`) — NOT the mm-space
            // wall path. Mirrors classic-perimeters' own per-island loop
            // (`for (poly_idx, poly) in outer_polys.iter().enumerate()`,
            // lib.rs ~888-902): a region may contain several disjoint
            // islands of the same color, and each island's own sharp
            // corners must contribute candidates, not just the first
            // island's. Holes are not iterated — contours only, same as
            // classic.
            let seam_candidate_angle_threshold_deg =
                config.require_float("seam_candidate_angle_threshold_deg")? as f32;
            for (poly_idx, polygon) in polygons.iter().enumerate() {
                let mut candidates = generate_sharp_corner_seam_candidates(
                    &polygon.contour,
                    z,
                    seam_candidate_angle_threshold_deg,
                );
                let enforcer_polys = seam_paint_boxes(
                    poly_idx,
                    polygon,
                    region.segment_annotations(),
                    "seam_enforcer",
                );
                let blocker_polys = seam_paint_boxes(
                    poly_idx,
                    polygon,
                    region.segment_annotations(),
                    "seam_blocker",
                );
                apply_seam_paint_bias(&mut candidates, &enforcer_polys, &blocker_polys);
                for candidate in candidates {
                    output.push_seam_candidate(candidate.position, candidate.score)?;
                }
            }

            publish_infill_areas(&inner_contour, &[], resolution_units, output)?;
        }

        Ok(())
    }
}

/// Converts inner-contour marker lines to the region's infill area and
/// publishes it. Matches canonical `WallToolPaths::separateOutInnerContour`:
/// skip odd lines (centerline single beads), convert closed even lines to
/// polygons, then union to normalize winding. An empty result publishes
/// nothing.
///
/// `extra_areas` are unioned into the result before publishing. Canonical
/// `process_arachne`'s one-wall-top branch sets
/// `infill_contour = union_ex(top_expolygons, inner_wall_tool_paths.getInnerContour())`
/// — the top sub-area contributes its FULL polygon set, not the single-wall
/// pass's inner contour (which is that same area shrunk by the wall's width).
fn publish_infill_areas(
    inner_contour: &[ExtrusionLine],
    extra_areas: &[ExPolygon],
    resolution_units: f64,
    output: &mut PerimeterOutputBuilder,
) -> Result<(), ModuleError> {
    let mut infill_candidates: Vec<ExPolygon> = inner_contour
        .iter()
        .filter(|line| !line.is_odd && line.is_closed)
        .map(|line| ExPolygon {
            contour: Polygon {
                points: line
                    .junctions
                    .iter()
                    .map(|j| Point2 {
                        x: mm_to_units(j.p.x),
                        y: mm_to_units(j.p.y),
                    })
                    .collect(),
            },
            holes: Vec::new(),
        })
        .collect();
    // Canonical `union_ex(top_expolygons, inner.getInnerContour())`: the extra
    // areas join the candidate set BEFORE the winding-normalizing union, so
    // the single union produces the correct hole structure across both
    // sources. `extra_areas` are mm-space ExPolygons already in units.
    infill_candidates.extend_from_slice(extra_areas);
    if !infill_candidates.is_empty() {
        let infill_areas = slicer_sdk::host::clip_polygons(
            &infill_candidates,
            &[],
            slicer_sdk::host::ClipOperation::Union,
        );
        // OrcaSlicer `resolution` (site 5): canonical's arachne path simplifies
        // the infill contour before deriving the fill area
        // (`for (ExPolygon& ex : infill_contour) ex.simplify_p(m_scaled_resolution, &pp);
        //   ExPolygons not_filled_exp = union_ex(pp);`).
        let infill_areas =
            slicer_sdk::contour_resolution::simplify_p(&infill_areas, resolution_units);
        if !infill_areas.is_empty() {
            output.set_infill_areas(infill_areas)?;
        }
    }
    Ok(())
}

impl ArachnePerimeters {
    /// Builds `WallLoop`s from Arachne `ExtrusionLine`s, applying the same
    /// bridge/overhang/thin-wall/winding normalization as the single-pass
    /// emission path (`run_perimeters`'s per-region loop).
    fn build_walls(
        &self,
        lines: &[ExtrusionLine],
        region: &SliceRegionView,
        z: f32,
        polygons: &[ExPolygon],
        params: &ArachneParams,
        contour_should_be_ccw: bool,
        layer_height_mm: f32,
        nozzle_diameter_mm: f32,
        bridge_flow_ratio: f32,
        thick_bridges: bool,
        context: &PerimeterSpatialContext,
        overhang_annotations_consumed: bool,
    ) -> Result<(Vec<WallLoop>, Vec<bool>), ModuleError> {
        let bridge_areas = region.bridge_areas();
        let prev_layer_boundary = region.prev_layer_boundary();
        let mut walls: Vec<WallLoop> = Vec::with_capacity(lines.len());
        let mut is_contour_flags: Vec<bool> = Vec::with_capacity(lines.len());
        // Canonical `traverse_extrusions` tests `pg_extrusions.size()`, which
        // counts every line in the region's inset vector. This port counts
        // nonempty lines: an empty line never becomes a wall, and the two-line
        // term only has behavioural meaning for nonempty lines. The counts
        // differ only when an empty `ExtrusionLine` shares a batch with nonempty
        // ones; the pipeline does not emit such a batch, and the property
        // roster's explicit empty line is a defensive input.
        let region_line_count = lines.iter().filter(|l| !l.junctions.is_empty()).count();
        for line in lines {
            let (role, classified_loop_type) = classify_line(line, params.print_thin_walls);
            let mut path = extrusion_line_to_extrusion_path3d(line, role);
            if path.points.is_empty() {
                continue;
            }
            // Source-junction XY winding, measured before any per-point
            // mutation (local positive shoelace = CCW). Consumed by the G1
            // winding normalization below; nothing between here and there
            // moves a point's XY.
            let input_signed_area = signed_area_of_points(&path.points);
            // Canonical `ExtrusionLine::is_contour` is closed AND clockwise:
            // Arachne emits contour junctions clockwise and hole junctions
            // counter-clockwise. Carry that contour/hole fact in `loop_type`
            // (`LoopType::Hole`) for `fuzzy-skin`'s canonical `should_fuzzify`
            // gate; open lines pass through unchanged (canonical treats them
            // as contour-like) and retain the inset-derived classification.
            let input_clockwise = input_signed_area < 0.0;
            let is_thin_wall_line = classified_loop_type == LoopType::ThinWall;
            let loop_type = if line.is_closed && !input_clockwise {
                LoopType::Hole
            } else {
                classified_loop_type
            };
            for pt in &mut path.points {
                pt.z = z;
                // Beading junction widths are Flow SPACING values, not extrusion
                // widths: `arachne_params_from_config` feeds the strategy stack
                // `line_width_to_spacing(...)` because canonical does
                // (`bead_width_0 = ext_perimeter_spacing`). Canonical converts
                // back at emission — `VariableWidth.cpp::thick_polyline_to_multi_path`
                // does `flow.with_width(unscale(w) + height * (1 - PI/4))`, reached
                // from `PerimeterGenerator.cpp::traverse_extrusions` via
                // `extrusion_paths_append(dst, ExtrusionLine, role, flow)`. This
                // is that conversion, at the matching seam (the ExtrusionLine ->
                // path boundary), and it must run BEFORE `widths` is snapshotted
                // below so the width_profile carries the true width too.
                //
                // Omitting it emitted spacing as width: 0.3571mm for a 0.4mm
                // wall, ~10.7% narrow on every arachne wall at default config
                // (D-160). Do NOT "simplify" this away — `classic-perimeters`
                // needs no such step only because it never converts its widths
                // to spacing in the first place (see its `bead_flow_width_mm`
                // comment); arachne does, so it must convert back.
                pt.width = flow_to_width(pt.width, layer_height_mm);
            }
            let num_points = path.points.len();
            let mut widths: Vec<f32> = path.points.iter().map(|p| p.width).collect();

            // D-154: Arachne's beading-derived vertices have no index
            // correspondence to `polygons`' original vertex ordering — not
            // even for the outer wall, unlike classic-perimeters' simple
            // polygon-offset walls — so paint attribution always uses
            // `build_wall_flags`'s geometric-reprojection path (nearest
            // original vertex/edge) rather than its index-based fallback.
            // `ring_pts_units` (mm→units, matching `polygons`' coordinate
            // space) is also reused below for the bridge-area lookup.
            let ring_pts_units: Vec<Point2> = path
                .points
                .iter()
                .map(|p| Point2 {
                    x: mm_to_units(p.x),
                    y: mm_to_units(p.y),
                })
                .collect();
            let is_outer = line.inset_idx == 0;
            let (mut feature_flags, boundary_type) = build_wall_flags(
                num_points,
                usize::MAX, // unused by the reprojection path; no single original poly_idx applies to a beading-derived wall
                region.segment_annotations(),
                is_outer,
                Some(&ring_pts_units),
                Some(polygons),
                false, // D14 painted-variant fuzzy skin (variant_chain) is not wired into arachne-perimeters yet — out of scope here
            );

            // AC-3 (packet 148): is_thin_wall is set on every vertex of a
            // ThinWall wall only — never on Outer/Inner walls, even if
            // geometrically narrow (mirrors classic-perimeters' own
            // is_thin_wall flag shape).
            if is_thin_wall_line {
                for flag in &mut feature_flags {
                    flag.is_thin_wall = true;
                }
            }

            // AC-4 (packet 148): is_bridge is set per-vertex, ONLY on
            // Outer/Inner-role walls (never ThinWall/GapFill/NonPlanarShell),
            // for every vertex whose path point lies inside one of the
            // region's bridge areas. Hole rings keep their depth-derived
            // OuterWall/InnerWall role, so they remain bridge-eligible exactly
            // as before the contour/hole `loop_type` split.
            if !bridge_areas.is_empty()
                && matches!(
                    path.role,
                    ExtrusionRole::OuterWall | ExtrusionRole::InnerWall
                )
            {
                for i in 0..path.points.len() {
                    let units_pt = ring_pts_units[i];
                    if context.is_bridge(&units_pt) {
                        feature_flags[i].is_bridge = true;
                        // D4/packet 150 step 5: bridge vertices get the
                        // bridging flow factor, whose round-cross-section
                        // formula needs the true mm flow width.
                        //
                        // This used to call `flow_to_width(path.points[i].width,
                        // ...)` to recover that width, because the vertex still
                        // held a raw beading SPACING. It no longer does — the
                        // spacing -> width conversion now happens once, at the
                        // emission seam above, per canonical
                        // `thick_polyline_to_multi_path`. Converting again here
                        // would add `height * (1 - PI/4)` twice and over-state
                        // bridge flow.
                        path.points[i].flow_factor = bridging_flow(
                            bridge_flow_ratio,
                            thick_bridges,
                            nozzle_diameter_mm,
                            path.points[i].width,
                            layer_height_mm,
                        );
                    }
                }
            }

            // Ticket 142: distance and quartile are the same query. The raw
            // signed distance decides presence (a vertex is overhanging iff it
            // lies outside the previous layer) and the bucket; the stored
            // distance keeps its historical +0.5 x width offset. Stamping both
            // from one measurement replaces the old band-polygon lookup.
            if overhang_annotations_consumed && !prev_layer_boundary.is_empty() {
                for pt in &mut path.points {
                    let raw = context.signed_distance_to_boundary(pt.x, pt.y);
                    pt.overhang_distance_mm = Some(raw + 0.5 * pt.width);
                    pt.overhang_quartile = context.overhang_quartile_from_raw_distance(raw);
                }
            }

            // G1 (packet 151, Step 2): normalize CLOSED loop winding to
            // wall_direction, per canonical `traverse_extrusions`
            // (`PerimeterGenerator.cpp`):
            //
            //   if (extrusion->is_closed) {
            //       if ((wall_direction == CounterClockwise) ==
            //           (pg_extrusion.is_contour || pg_extrusions.size() == 2))
            //           make_counter_clockwise(); else make_clockwise();
            //   } else { /* open line: no reorientation */ }
            //
            // `pg_extrusion.is_contour` is `ExtrusionLine::is_contour`
            // (`ExtrusionLine.cpp`): the line is closed AND its junction polygon
            // is clockwise ("Arachne produces contour with clockwise orientation
            // and holes with counterclockwise orientation"). Contour/hole is
            // therefore the line's own INPUT winding, measured before any
            // mutation (local positive shoelace = CCW). `pg_extrusions` is the
            // region's ordered nonempty line list, so a two-line region (one
            // outer + one inner) winds both lines like contours.
            //
            // This replaced a rule keyed off `boundary_type`
            // (`ExteriorSurface` = contour, anything else = hole — in practice
            // inset 0 = contour, every inset > 0 = hole) and applied to every
            // >= 3-point line. It was wrong twice over: it reoriented open
            // lines, which canonical never does, and it classified by inset
            // rather than winding — inner insets of the outer contour were
            // wound as holes, a hole's own inset-0 wall as a contour, and the
            // two-line term was absent. `boundary_type` stays a PnP paint
            // concept (`build_wall_flags`) and plays no part in winding.
            //
            // The raw contour class is captured here, before winding
            // normalization, and returned alongside each `WallLoop` for the
            // steep-overhang pass (`ExtrusionLine::is_contour()` equivalent;
            // open lines are always `false`). Overhang reversal is applied
            // later by the shared primitive, never by this winding step.
            let input_clockwise = input_signed_area < 0.0;
            let is_contour_line = line.is_closed && input_clockwise;
            let wants_ccw = contour_should_be_ccw == (is_contour_line || region_line_count == 2);
            // Only closed lines are reoriented; an open line keeps its input
            // order and is never given a synthesized closing edge.
            if line.is_closed && path.points.len() >= 3 {
                let is_ccw = input_signed_area > 0.0;
                if is_ccw != wants_ccw {
                    // Every point-indexed field must move with its point.
                    // `width_profile.widths[i]` is documented as "one width per
                    // vertex in path.points" and `feature_flags[i]` is the
                    // per-vertex bridge/thin/paint flag for that same vertex, so
                    // reversing the coordinates alone silently attaches each
                    // width and flag to the wrong geometric point — invisible on
                    // uniform-width, symmetric-flag fixtures and wrong on real
                    // variable-width Arachne output. The `widths` snapshot stays
                    // where it is (above the per-index bridge/overhang loops,
                    // which read each point's own `path.points[i].width` while
                    // the points are still in the emission order); reversing it
                    // here preserves that documented ordering. `ring_pts_units`
                    // is deliberately not reversed: it is only read before this
                    // point, and the reversal happens after every per-index
                    // query.
                    path.points.reverse();
                    widths.reverse();
                    feature_flags.reverse();
                }
            }

            walls.push(WallLoop {
                perimeter_index: line.inset_idx,
                loop_type,
                path,
                width_profile: WidthProfile { widths },
                feature_flags,
                boundary_type,
            });
            is_contour_flags.push(is_contour_line);
        }

        Ok((walls, is_contour_flags))
    }

    /// G3 part 2 (packet 152 Step 4): second `WallToolPaths` pass for a
    /// non-topmost region whose top surface is a SUB-AREA.
    ///
    /// Mirrors `PerimeterGenerator.cpp:2160-2246`: derive the top sub-area, run
    /// a single wall over it, run a second pass over the non-top remainder with
    /// `inner_loop_number + 1` walls, renumber each inner wall's `inset_idx`
    /// (`perimeter_index`) by +1 BEFORE the merge, then concatenate.
    ///
    /// The top-area source here is PnP's `top_solid_fill` (the host's
    /// precomputed top-region polygon) rather than Orca's
    /// `diff_ex(infill_contour, upper_slices_clipped)` — PnP has no
    /// `upper_slices`/lower-slices access on the region view. This divergence is
    /// recorded in `D-152-TOP-AREA-SOURCE`.
    fn emit_only_one_wall_top_second_pass(
        &self,
        region: &SliceRegionView,
        wall_outline: &[ExPolygon],
        paint_outline: &[ExPolygon],
        exposed_top: &[ExPolygon],
        z: f32,
        params: &ArachneParams,
        base_max_bead_count: u32,
        config: &ConfigView,
        contour_should_be_ccw: bool,
        lower_footprint: &LowerFootprint,
        steep_params: &SteepOverhangParams,
        overhang_split: Option<&OverhangWallSpec>,
        layer_height_mm: f32,
        nozzle_diameter_mm: f32,
        bridge_flow_ratio: f32,
        thick_bridges: bool,
        context: &PerimeterSpatialContext,
        overhang_annotations_consumed: bool,
        output: &mut PerimeterOutputBuilder,
    ) -> Result<(), ModuleError> {
        // OrcaSlicer `resolution`: the same print-level tolerance the single-pass
        // path uses, re-read here because this method receives only `config`.
        let resolution_units = effective_resolution_units(config)?;
        let sequence =
            if params.wall_sequence == WallSequence::InnerOuterInner && params.is_initial_layer {
                WallSequence::InnerOuter
            } else {
                params.wall_sequence
            };
        // Step 1: top-area derivation. PnP uses the exposed part of
        // `top_solid_fill` (`top_solid_fill − internal_solid_fill`, see
        // D-152-TOP-AREA-SOURCE); Orca derives
        // `diff_ex(infill_contour, upper_slices_clipped)`.
        let mut top_area: Vec<ExPolygon> = exposed_top.to_vec();

        // Step 3: `min_width_top_surface` filter via `require_abs_value`
        // (packet 06: `float_or_percent`-typed, resolved against the
        // perimeter width; the previous `.unwrap_or(0.0)` fallback becomes a
        // hard requirement on the resolved view's key).
        let perimeter_width_mm = params.preferred_bead_width_outer;
        let min_width_top =
            config.require_abs_value("min_width_top_surface", perimeter_width_mm)?;
        if min_width_top > 0.0 {
            top_area.retain(|ep| (ex_polygon_min_width_mm(ep) as f64) >= min_width_top);
        }

        // Step 4: `offset2_ex` shrink by `-top_surface_min_width` then expand by
        // `+top_surface_min_width + 0.85*perimeter_width` (thin-lettering
        // preservation; the `0.85` magic constant is kept verbatim from Orca).
        let expanded = offset2_ex(
            &top_area,
            -min_width_top,
            min_width_top + 0.85 * perimeter_width_mm,
            OffsetJoinType::Miter,
            3.0,
        );
        let mut top_expolygons = if expanded.is_empty() {
            top_area
        } else {
            expanded
        };

        // P94 (packet orca-feature-gaps_73): canonical process_arachne paths.
        // `top_fill_replaces_inner_walls` selects full-region wall generation
        // with inner walls clipped over the top; without it, a depth-0 ledge
        // region (exposed top sub-area, region continues upward) keeps the
        // full outer wall and onions inner walls over the non-top remainder
        // inside the outer wall.
        let top_shell_layers_cfg = config.get_int("top_shell_layers").unwrap_or(3).max(0) as u32;
        let top_surface_expansion = config.get_float("top_surface_expansion").unwrap_or(0.0);
        let replace_inner_walls = top_fill_replaces_inner_walls(
            top_shell_layers_cfg,
            config_top_surface_density_pct(config),
            top_surface_expansion,
        );
        let depth0_ledge = region.top_shell_index() == Some(0);
        if replace_inner_walls || depth0_ledge {
            return self.emit_one_wall_top_canonical(
                region,
                wall_outline,
                paint_outline,
                &mut top_expolygons,
                z,
                params,
                base_max_bead_count,
                config,
                contour_should_be_ccw,
                lower_footprint,
                steep_params,
                overhang_split,
                layer_height_mm,
                nozzle_diameter_mm,
                bridge_flow_ratio,
                thick_bridges,
                context,
                overhang_annotations_consumed,
                output,
                replace_inner_walls,
            );
        }

        // Step 2 (bridge exclusion): Orca carves out `lower_slices_clipped`
        // from the top area; PnP has no `lower_slices` access on the region
        // view, so this step is SKIPPED — recorded in D-152-TOP-AREA-SOURCE.

        // First contribution: the top sub-area's single wall (inset_idx == 0).
        let mut top_params = *params;
        top_params.max_bead_count = 2;
        let (top_lines, top_inner) =
            match slicer_sdk::host::generate_arachne_walls(&top_expolygons, &top_params) {
                Ok(r) => r,
                Err(e) => {
                    slicer_sdk::host::log_warn(&format!(
                        "arachne-perimeters: G3p2 top-area wall generation failed for region \
                         object_id={} region_id={}: {e}",
                        region.object_id(),
                        region.region_id()
                    ));
                    return Ok(());
                }
            };
        let (mut top_walls, top_contour_flags) = self.build_walls(
            &top_lines,
            region,
            z,
            &top_expolygons,
            params,
            contour_should_be_ccw,
            layer_height_mm,
            nozzle_diameter_mm,
            bridge_flow_ratio,
            thick_bridges,
            context,
            overhang_annotations_consumed,
        )?;

        // Not-top remainder. Generation comes from the SHRUNK outline, because
        // canonical derives this pass's region from the first pass's
        // `infill_contour` (`offset_ex(diff(infill_contour, top_expolygons),
        // wall_0_inset)`), and that contour belongs to the `last_p` family; the
        // unshrunk region polygon would re-introduce the bump. Paint
        // reprojection keeps the region's identity outline, exactly as the
        // single-pass path does.
        let not_top = difference_ex(wall_outline, &top_expolygons);
        if not_top.is_empty() {
            // Step 8: empty-top fallback — rerun over the full region with
            // `inner_loop_number + 2` walls.
            let mut fb_params = *params;
            fb_params.max_bead_count = base_max_bead_count + 2;
            let (fb_lines, fb_inner) =
                match slicer_sdk::host::generate_arachne_walls(wall_outline, &fb_params) {
                    Ok(r) => r,
                    Err(e) => {
                        slicer_sdk::host::log_warn(&format!(
                            "arachne-perimeters: G3p2 fallback generation failed for region \
                             object_id={} region_id={}: {e}",
                            region.object_id(),
                            region.region_id()
                        ));
                        return Ok(());
                    }
                };
            let (mut fb_walls, fb_contour_flags) = self.build_walls(
                &fb_lines,
                region,
                z,
                paint_outline,
                params,
                contour_should_be_ccw,
                layer_height_mm,
                nozzle_diameter_mm,
                bridge_flow_ratio,
                thick_bridges,
                context,
                overhang_annotations_consumed,
            )?;
            reorient_steep_wall_groups(
                &mut [(&mut fb_walls, fb_contour_flags.as_slice())],
                region,
                lower_footprint,
                steep_params,
                overhang_split,
            );
            commit_wall_sequence(&mut fb_walls, sequence);
            for w in fb_walls {
                output.push_wall_loop(w)?;
            }
            // Canonical: the fallback pass's inner contour is the infill contour.
            publish_infill_areas(&fb_inner, &[], resolution_units, output)?;
            return Ok(());
        }

        // Step 5: second pass over the non-top remainder with
        // `inner_loop_number + 1` walls (here, the region's base bead count),
        // inset 0.
        let paint_not_top = difference_ex(paint_outline, &top_expolygons);
        let mut second_params = *params;
        second_params.max_bead_count = base_max_bead_count;
        let (mut second_lines, second_inner) =
            match slicer_sdk::host::generate_arachne_walls(&not_top, &second_params) {
                Ok(result) => result,
                Err(e) => {
                    slicer_sdk::host::log_warn(&format!(
                        "arachne-perimeters: G3p2 second-pass generation failed for region \
                         object_id={} region_id={}: {e}",
                        region.object_id(),
                        region.region_id()
                    ));
                    // The remainder is too thin to wall (typically a sliver
                    // around an almost fully exposed top). Returning here used
                    // to discard the top wall built above as well, leaving the
                    // layer with no perimeter at all; keep what was built.
                    reorient_steep_wall_groups(
                        &mut [(&mut top_walls, top_contour_flags.as_slice())],
                        region,
                        lower_footprint,
                        steep_params,
                        overhang_split,
                    );
                    for w in top_walls {
                        output.push_wall_loop(w)?;
                    }
                    publish_infill_areas(&top_inner, &top_expolygons, resolution_units, output)?;
                    return Ok(());
                }
            };

        // Step 6: renumber inner walls (+1) BEFORE merge. Mirrors Orca's
        // `++el.inset_idx` on each inner perimeter (`PerimeterGenerator.cpp:
        // 2160-2246`): every inner `ExtrusionLine` (inset_idx > 0) from the
        // second pass gets its `inset_idx` incremented by 1 so the merged
        // non-top remainder walls sit one inset deeper than the single top
        // wall.
        for line in &mut second_lines {
            if line.inset_idx > 0 {
                line.inset_idx += 1;
            }
        }
        let (mut second_walls, second_contour_flags) = self.build_walls(
            &second_lines,
            region,
            z,
            &paint_not_top,
            params,
            contour_should_be_ccw,
            layer_height_mm,
            nozzle_diameter_mm,
            bridge_flow_ratio,
            thick_bridges,
            context,
            overhang_annotations_consumed,
        )?;

        // Canonical merges the second-pass inner perimeters into the island's
        // perimeters before ordering, so one traverse sees the top wall and
        // the second-pass inner walls under one shared flag set.
        reorient_steep_wall_groups(
            &mut [
                (&mut top_walls, top_contour_flags.as_slice()),
                (&mut second_walls, second_contour_flags.as_slice()),
            ],
            region,
            lower_footprint,
            steep_params,
            overhang_split,
        );

        // Step 7: merge — top single wall + renumbered second-pass inner walls.
        for w in top_walls {
            output.push_wall_loop(w)?;
        }
        commit_wall_sequence(&mut second_walls, sequence);
        for w in second_walls {
            output.push_wall_loop(w)?;
        }
        // Canonical `process_arachne`:
        // `infill_contour = union_ex(top_expolygons, inner_wall_tool_paths.getInnerContour())`.
        // The top sub-area contributes its FULL `top_expolygons` set (the
        // second pass's `infill_contour` operand), not the single-wall pass's
        // inner contour — that contour is the same area shrunk by the wall's
        // own width, so unioning it would leave a ring of the top surface
        // unfilled.
        publish_infill_areas(&second_inner, &top_expolygons, resolution_units, output)?;
        Ok(())
    }

    /// Canonical `process_arachne` only-one-wall-top paths (P94):
    /// - `clip_over_top = true`: generate a single outer wall over the full
    ///   `wall_outline`, generate the inner walls over the full outline (one
    ///   fewer wall), clip them over the top region with
    ///   `clip_inner_walls_over_top`, renumber `inset_idx += 1`, and publish
    ///   `union(top_expolygons, inner_contour)`.
    /// - `clip_over_top = false` (depth-0 ledge without expansion): same outer
    ///   wall over the full outline, inner walls over the non-top remainder
    ///   inside the outer wall.
    #[allow(clippy::too_many_arguments)]
    fn emit_one_wall_top_canonical(
        &self,
        region: &SliceRegionView,
        wall_outline: &[ExPolygon],
        paint_outline: &[ExPolygon],
        top_expolygons: &mut Vec<ExPolygon>,
        z: f32,
        params: &ArachneParams,
        base_max_bead_count: u32,
        config: &ConfigView,
        contour_should_be_ccw: bool,
        lower_footprint: &LowerFootprint,
        steep_params: &SteepOverhangParams,
        overhang_split: Option<&OverhangWallSpec>,
        layer_height_mm: f32,
        nozzle_diameter_mm: f32,
        bridge_flow_ratio: f32,
        thick_bridges: bool,
        context: &PerimeterSpatialContext,
        overhang_annotations_consumed: bool,
        output: &mut PerimeterOutputBuilder,
        clip_over_top: bool,
    ) -> Result<(), ModuleError> {
        let resolution_units = effective_resolution_units(config)?;
        let sequence =
            if params.wall_sequence == WallSequence::InnerOuterInner && params.is_initial_layer {
                WallSequence::InnerOuter
            } else {
                params.wall_sequence
            };

        // First pass: single outer wall over the full outline
        // (canonical `WallToolPaths(..., loop_number + 1 = 1, ...)`).
        let mut outer_params = *params;
        outer_params.max_bead_count = 2;
        let (outer_lines, outer_inner) =
            match slicer_sdk::host::generate_arachne_walls(wall_outline, &outer_params) {
                Ok(result) => result,
                Err(e) => {
                    slicer_sdk::host::log_warn(&format!(
                        "arachne-perimeters: P94 outer wall generation failed for region \
                         object_id={} region_id={}: {e}",
                        region.object_id(),
                        region.region_id()
                    ));
                    return Ok(());
                }
            };

        let perimeter_width_mm = inner_wall_width_for_clip(config, nozzle_diameter_mm)?;
        let inner_max_bead_count = base_max_bead_count.saturating_sub(2);

        if inner_max_bead_count >= 2 {
            let outer_inner_polys = inner_contour_to_expolygons(&outer_inner);
            let inner_region_geom = if outer_inner_polys.is_empty() {
                wall_outline.to_vec()
            } else {
                outer_inner_polys
            };
            let inner_geom: Vec<ExPolygon> = if clip_over_top {
                inner_region_geom
            } else {
                difference_ex(&inner_region_geom, top_expolygons)
            };
            if !inner_geom.is_empty() {
                let mut inner_params = *params;
                inner_params.max_bead_count = inner_max_bead_count;
                match slicer_sdk::host::generate_arachne_walls(&inner_geom, &inner_params) {
                    Ok((mut inner_lines, inner_inner)) => {
                        if clip_over_top {
                            let (mut kept, kept_over_top) = clip_inner_walls_over_top(
                                &inner_lines,
                                top_expolygons,
                                perimeter_width_mm,
                            );
                            if !kept_over_top.is_empty() {
                                *top_expolygons = difference_ex(top_expolygons, &kept_over_top);
                            }
                            for line in &mut kept {
                                line.inset_idx += 1;
                            }
                            inner_lines = kept;
                        } else {
                            for line in &mut inner_lines {
                                line.inset_idx += 1;
                            }
                        }
                        let mut all_lines = outer_lines;
                        all_lines.extend(inner_lines);
                        let (mut walls, contour_flags) = self.build_walls(
                            &all_lines,
                            region,
                            z,
                            paint_outline,
                            params,
                            contour_should_be_ccw,
                            layer_height_mm,
                            nozzle_diameter_mm,
                            bridge_flow_ratio,
                            thick_bridges,
                            context,
                            overhang_annotations_consumed,
                        )?;
                        reorient_steep_wall_groups(
                            &mut [(&mut walls, contour_flags.as_slice())],
                            region,
                            lower_footprint,
                            steep_params,
                            overhang_split,
                        );
                        commit_wall_sequence(&mut walls, sequence);
                        for w in walls {
                            output.push_wall_loop(w)?;
                        }
                        publish_infill_areas(
                            &inner_inner,
                            top_expolygons,
                            resolution_units,
                            output,
                        )?;
                        return Ok(());
                    }
                    Err(e) => {
                        slicer_sdk::host::log_warn(&format!(
                            "arachne-perimeters: P94 inner wall generation failed for region \
                             object_id={} region_id={}: {e}",
                            region.object_id(),
                            region.region_id()
                        ));
                    }
                }
            }
        }

        // Outer wall only (single-wall region, or inner pass failed).
        let (mut walls, contour_flags) = self.build_walls(
            &outer_lines,
            region,
            z,
            paint_outline,
            params,
            contour_should_be_ccw,
            layer_height_mm,
            nozzle_diameter_mm,
            bridge_flow_ratio,
            thick_bridges,
            context,
            overhang_annotations_consumed,
        )?;
        reorient_steep_wall_groups(
            &mut [(&mut walls, contour_flags.as_slice())],
            region,
            lower_footprint,
            steep_params,
            overhang_split,
        );
        commit_wall_sequence(&mut walls, sequence);
        for w in walls {
            output.push_wall_loop(w)?;
        }
        let extra: &[ExPolygon] = if clip_over_top && base_max_bead_count > 2 {
            top_expolygons
        } else {
            &[]
        };
        publish_infill_areas(&outer_inner, extra, resolution_units, output)?;
        Ok(())
    }
}

/// Read `top_surface_density` opportunistically from the module ConfigView;
/// absent falls back to canonical 100% until ticket 221 declares the key.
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

/// Inner-wall extrusion width (mm) for the canonical
/// `perimeter_width = perimeter_flow.scaled_width()` argument to
/// `clip_inner_walls_over_top`.
fn inner_wall_width_for_clip(
    config: &ConfigView,
    nozzle_diameter_mm: f32,
) -> Result<f32, ModuleError> {
    let inner =
        config.require_abs_value("inner_wall_line_width", nozzle_diameter_mm as f64)? as f32;
    if inner > 0.0 {
        return Ok(inner);
    }
    let line_width = config.get_float("line_width").unwrap_or(0.0) as f32;
    if line_width > 0.0 {
        Ok(line_width)
    } else {
        Ok(1.125 * nozzle_diameter_mm)
    }
}

fn inner_contour_to_expolygons(inner_contour: &[ExtrusionLine]) -> Vec<ExPolygon> {
    let polys: Vec<ExPolygon> = inner_contour
        .iter()
        .filter(|line| !line.is_odd && line.is_closed)
        .map(|line| ExPolygon {
            contour: Polygon {
                points: line
                    .junctions
                    .iter()
                    .map(|j| Point2 {
                        x: mm_to_units(j.p.x),
                        y: mm_to_units(j.p.y),
                    })
                    .collect(),
            },
            holes: Vec::new(),
        })
        .collect();
    if polys.is_empty() {
        Vec::new()
    } else {
        slicer_sdk::host::clip_polygons(&polys, &[], slicer_sdk::host::ClipOperation::Union)
    }
}

/// Minimum bounding-box extent (mm) of an `ExPolygon`'s outer contour. Used by
/// the `min_width_top_surface` filter (G3 part 2) to drop top sub-areas too
/// narrow to carry a bead.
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

// Owner-local, opt-in properties for the three private kernels above
// (`classify_line`, `ArachnePerimeters::build_walls`, `commit_wall_sequence`).
// The two gates stay stacked and separate: `#[cfg(test)]` confines the module to
// test builds, and `#[cfg(feature = "property_testing")]` makes the properties
// opt-in. Neither form is a literal-scanner mechanism — see that file's own
// AC-8 note.
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ConfigKey, ConfigValue};
    use std::collections::HashMap;

    /// G9 wiring (AC-6b, packet 151 Step 5): `ArachneParams.smallest_line_segment_squared`
    /// must equal `wall_maximum_resolution²` (mm²) and `allowed_error_distance_squared`
    /// must equal `wall_maximum_deviation²` (mm²) — NOT the `meshfix_*`-sourced defaults.
    /// Values are plain mm and squared directly (no coordinate ÷100).
    ///
    /// Item-11 migration (packet 06): the classified reads in
    /// `arachne_params_from_config` are now `require_*`, so this view holds
    /// every key that path reads. The two G9 keys keep this test's authored
    /// overrides (0.5 / 0.025) so the wiring assertions stay discriminating;
    /// every other held key sits at its manifest default. `line_width` holds
    /// its post-expansion default — the raw manifest default 0 is the auto
    /// sentinel the host expands to `1.125 * nozzle_diameter` at Phase B
    /// (slicer-config `expand_automatic_values`), and a raw 0 cannot survive
    /// the D-162 negative-spacing gate.
    /// Packet orca-feature-gaps_30: `effective_resolution_units` applies
    /// canonical `process_arachne`'s `0.2 * m_scaled_resolution` tightening
    /// when `enable_arc_fitting` is on and clamps through `tolerance_units`'s
    /// `RESOLUTION_FLOOR_MM = 0.001` (10 units) floor.
    #[test]
    fn effective_resolution_units_tightens_and_clamps_to_floor() {
        let view = |resolution: f64, arc: Option<bool>| {
            let mut fields: HashMap<ConfigKey, ConfigValue> = HashMap::new();
            fields.insert("resolution".to_string(), ConfigValue::Float(resolution));
            if let Some(enabled) = arc {
                fields.insert("enable_arc_fitting".to_string(), ConfigValue::Bool(enabled));
            }
            ConfigView::from_map(fields)
        };

        // 0.05 mm -> 0.01 mm = 100 units when arc fitting is on; 500 units off.
        let on = effective_resolution_units(&view(0.05, Some(true))).expect("resolves");
        let off = effective_resolution_units(&view(0.05, Some(false))).expect("resolves");
        let absent = effective_resolution_units(&view(0.05, None)).expect("resolves");
        assert!(
            (on - 100.0).abs() < 1e-4,
            "arc on 0.05 -> 0.01 mm = 100 units, got {on}"
        );
        assert!(
            (off - 500.0).abs() < 1e-3,
            "arc off 0.05 = 500 units, got {off}"
        );
        let direct_001 = effective_resolution_units(&view(0.01, Some(false))).expect("resolves");
        assert!(
            (on - direct_001).abs() < 1e-4,
            "arc-on 0.05 (0.2 * 0.05 mm) must equal direct 0.01 mm: {on} vs {direct_001}"
        );
        assert!(
            (absent - off).abs() < 1e-6,
            "absent enable_arc_fitting reads false"
        );

        // 0.2 * 0.002 = 0.0004 mm clamps to 0.001 mm = 10 units, matching
        // arc-off at the 0.001 mm floor.
        let floor_on = effective_resolution_units(&view(0.002, Some(true))).expect("resolves");
        let floor_off = effective_resolution_units(&view(0.001, Some(false))).expect("resolves");
        let coarse = effective_resolution_units(&view(0.002, Some(false))).expect("resolves");
        assert!(
            (floor_on - 10.0).abs() < 1e-6,
            "clamped floor must be 10 units, got {floor_on}"
        );
        assert!(
            (floor_off - 10.0).abs() < 1e-6,
            "0.001 mm floor = 10 units, got {floor_off}"
        );
        assert!(
            (coarse - 20.0).abs() < 1e-6,
            "0.002 mm = 20 units, got {coarse}"
        );
    }

    #[test]
    fn wall_maximum_resolution_wired() {
        let mut fields: HashMap<ConfigKey, ConfigValue> = HashMap::new();
        fields.insert(
            "wall_maximum_resolution".to_string(),
            ConfigValue::Float(0.5),
        );
        fields.insert(
            "wall_maximum_deviation".to_string(),
            ConfigValue::Float(0.025),
        );
        fields.insert("layer_height".to_string(), ConfigValue::Float(0.2));
        fields.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.4));
        fields.insert("line_width".to_string(), ConfigValue::Float(0.45));
        fields.insert("bridge_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert(
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert("outer_wall_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert("inner_wall_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert("wall_loops".to_string(), ConfigValue::Int(3));
        fields.insert("extra_perimeters".to_string(), ConfigValue::Int(0));
        fields.insert("precise_outer_wall".to_string(), ConfigValue::Bool(false));
        fields.insert(
            "wall_sequence".to_string(),
            ConfigValue::String("InnerOuter".to_string()),
        );
        let config = ConfigView::from_map(fields);
        let params = arachne_params_from_config(&config, false).expect("valid config");
        assert!(
            (params.smallest_line_segment_squared - 0.25).abs() < 1e-9,
            "expected smallest_line_segment_squared = 0.5² = 0.25 mm², got {}",
            params.smallest_line_segment_squared
        );
        assert!(
            (params.allowed_error_distance_squared - 0.000625).abs() < 1e-9,
            "expected allowed_error_distance_squared = 0.025² = 0.000625 mm², got {}",
            params.allowed_error_distance_squared
        );
    }
}
