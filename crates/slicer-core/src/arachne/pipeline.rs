// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Arachne/WallToolPaths.cpp
// (`WallToolPaths::generate` orchestrator).
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! End-to-end Arachne beading-strategy pipeline orchestration (packet 112,
//! Step 9A): chains every stage built across packets 110-112
//! (`preprocess_input_outline` -> `SkeletalTrapezoidationGraph::from_polygons`
//! -> `filter_central` -> `BeadingStrategyFactory::create_stack` ->
//! `assign_bead_counts` -> `propagate_beadings_upward`/`_downward` ->
//! `generate_toolpaths` -> `stitch_extrusions` -> `simplify_toolpaths` ->
//! `remove_small_lines`) into a single `&[ExPolygon] -> Vec<ExtrusionLine>`
//! entry point. This is the native pipeline the host-service bridge
//! (`slicer-wasm-host::host::generate_arachne_walls`, added alongside this
//! module) calls on behalf of a WASM guest that cannot itself link
//! `host-algos` (rayon + boostvoronoi are `cfg(not(target_arch = "wasm32"))`
//! only) — mirroring the existing `medial-axis` host-service bridge.
//!
//! # Honesty note (no OrcaSlicer oracle)
//!
//! Every stage this orchestrator calls documents its own from-first-principles
//! adaptation where this crate's simplified (quad-less, rib-less) skeletal
//! trapezoidation graph diverges from OrcaSlicer's richer topology — see
//! `crate::skeletal_trapezoidation::centrality`,
//! `crate::skeletal_trapezoidation::bead_count`,
//! `crate::skeletal_trapezoidation::propagation`, and
//! `crate::arachne::generate_toolpaths`'s own module-level doc comments. This
//! orchestrator adds no additional numeric claim on top of those — it only
//! asserts that chaining them together produces a self-consistent
//! `Vec<ExtrusionLine>` (non-empty, deterministic, exhibiting real per-junction
//! width variation), never that the result matches OrcaSlicer's
//! `WallToolPaths::generate` output.
//!
//! Host-only: every stage this module calls
//! (`crate::skeletal_trapezoidation::*`) is gated behind the `host-algos`
//! feature (matching `voronoi`, `algos`, `medial_axis`), so this module is
//! gated identically (see `crate::arachne`'s own module doc comment for why
//! `generate_toolpaths` — and now this orchestrator — is the one `arachne`
//! submodule that needs the narrower gate, unlike its preprocess/stitch/
//! simplify/remove_small siblings).

use slicer_ir::{ExPolygon, ExtrusionLine, UNITS_PER_MM};

use crate::arachne::generate_toolpaths::generate_toolpaths;
use crate::arachne::preprocess::{preprocess_input_outline, PreprocessParams};
use crate::arachne::{
    region_order::reorder_by_region_order, remove_empty_toolpaths, remove_small_lines,
    separate_out_inner_contour, simplify_toolpaths, stitch_extrusions,
};
use crate::beading::factory::{BeadingFactoryParams, BeadingStrategyFactory};
use crate::beading::BeadingStrategy;
use crate::perimeter_utils::WallSequence;
use crate::skeletal_trapezoidation::propagation::propagate_beadings_downward_with_transition_dist;
use crate::skeletal_trapezoidation::{
    apply_transitions, assign_bead_counts, filter_central, filter_noncentral_regions,
    filter_transition_mids, generate_all_transition_ends, generate_extra_ribs,
    generate_transition_mids, populate_beading_propagation, propagate_beadings_upward,
    BeadCountError, CentralityParams, SkeletalTrapezoidationGraph, SktError,
    TRANSITION_FILTER_DIST_UNITS,
};

pub use super::params::ArachneParams;

/// Errors from [`run_arachne_pipeline`].
#[derive(Debug, Clone, PartialEq)]
pub enum ArachnePipelineError {
    /// `preprocess_input_outline` reduced the input to nothing (e.g. every
    /// supplied polygon was smaller than
    /// `PreprocessParams::epsilon_offset_mm`).
    EmptyAfterPreprocess,
    /// `SkeletalTrapezoidationGraph::from_polygons` failed.
    Skt(SktError),
    /// `assign_bead_counts` failed.
    BeadCount(BeadCountError),
}

impl std::fmt::Display for ArachnePipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArachnePipelineError::EmptyAfterPreprocess => write!(
                f,
                "run_arachne_pipeline: input outline preprocessing produced no polygons"
            ),
            ArachnePipelineError::Skt(e) => write!(f, "run_arachne_pipeline: {e}"),
            ArachnePipelineError::BeadCount(e) => write!(f, "run_arachne_pipeline: {e}"),
        }
    }
}

impl std::error::Error for ArachnePipelineError {}

impl From<SktError> for ArachnePipelineError {
    fn from(e: SktError) -> Self {
        ArachnePipelineError::Skt(e)
    }
}

impl From<BeadCountError> for ArachnePipelineError {
    fn from(e: BeadCountError) -> Self {
        ArachnePipelineError::BeadCount(e)
    }
}

/// Builds a `BeadingFactoryParams` from `params`, starting from
/// `BeadingFactoryParams::default()` for every field this packet's brief
/// calls "remaining" (`outer_wall_offset`, `minimum_variable_line_ratio`,
/// `default_transition_length`) and overriding the fields `ArachneParams`
/// itself exposes, converting mm -> slicer units via `UNITS_PER_MM`.
/// `print_thin_walls` passes through unconverted (a plain `bool`);
/// `min_feature_size`/`min_bead_width` feed `min_input_width`/
/// `min_output_width` respectively (packet 112, Step 9C).
fn to_beading_factory_params(params: &ArachneParams) -> BeadingFactoryParams {
    let base_min_output_width = params.min_bead_width * UNITS_PER_MM;
    let initial_layer_min_output_width = params.initial_layer_min_bead_width * UNITS_PER_MM;

    BeadingFactoryParams {
        optimal_width: params.optimal_width * UNITS_PER_MM,
        preferred_bead_width_outer: params.preferred_bead_width_outer * UNITS_PER_MM,
        max_bead_count: params.max_bead_count as usize,
        distribution_count: params.distribution_count as usize,
        transition_filter_dist: params.transition_filter_dist * UNITS_PER_MM,
        default_transition_length: params.wall_transition_length * UNITS_PER_MM,
        min_input_width: params.min_feature_size * UNITS_PER_MM,
        min_output_width: if params.is_initial_layer {
            initial_layer_min_output_width
        } else {
            base_min_output_width
        },
        outer_wall_offset: params.outer_wall_offset * UNITS_PER_MM,
        print_thin_walls: params.print_thin_walls,
        wall_transition_angle: params.wall_transition_angle,
        initial_layer_min_bead_width: initial_layer_min_output_width,
        // Canonical `WallToolPaths::generate` converts `bead_width_0` /
        // `bead_width_x` back to extrusion WIDTHS against this layer height
        // before forming the middle-threshold denominators.
        layer_height: params.layer_height * UNITS_PER_MM,
        ..BeadingFactoryParams::default()
    }
}

/// Builds a `CentralityParams` from `params` and the constructed strategy,
/// converting mm -> slicer units.
///
/// Canonical `SkeletalTrapezoidation::updateIsCentral` derives its outer-edge
/// filter from the BEADING STRATEGY, not from a config key:
///
/// ```text
/// coord_t outer_edge_filter_length = beading_strategy.getTransitionThickness(0) / 2;
/// ```
///
/// `WallToolPaths::generate` constructs the strategy via
/// `BeadingStrategyFactory::makeStrategy` BEFORE `SkeletalTrapezoidation`, so
/// the strategy-derived value is what the predicate actually sees. The
/// configured `wall_transition_filter_deviation` is a DIFFERENT quantity
/// (canonical's `allowed_filter_deviation`, the line-width deviation
/// `filterTransitionMids` may introduce) and must not be substituted here:
/// on the defaults the two coincide only numerically, and they diverge as soon
/// as the outer width or `detect_thin_wall` changes. With
/// `WideningBeadingStrategy` present, `getTransitionThickness(0)` is
/// `min_input_width` (`min_feature_size`), not the default-stack value.
///
/// The `min_central_distance` floor is a PnP-internal extra (canonical has no
/// second predicate term); it keeps its config key and is passed through.
fn to_centrality_params(
    params: &ArachneParams,
    strategy: &dyn BeadingStrategy,
) -> CentralityParams {
    CentralityParams::new(
        strategy.get_transition_thickness(0) / 2.0,
        params.min_central_distance * UNITS_PER_MM,
    )
}

/// Gap threshold (mm) handed to [`stitch_extrusions`], per canonical
/// `WallToolPaths::stitchToolPaths` (`WallToolPaths.cpp`):
/// `stitch_distance = bead_width_x - 1`.
///
/// The operand is `bead_width_x` — the **inner** wall's bead width — not
/// `bead_width_0` (the outer wall's). `WallToolPaths::generate` calls
/// `stitchToolPaths(toolpaths, this->bead_width_x)`, and
/// `BeadingStrategyFactory::makeStrategy` is invoked as
/// `makeStrategy(bead_width_0, bead_width_x, ...)` against the signature
/// `makeStrategy(preferred_bead_width_outer, preferred_bead_width_inner, ...)`,
/// so `bead_width_x` == `preferred_bead_width_inner` == this crate's
/// [`ArachneParams::optimal_width`] (whose manifest entry records the same
/// mapping, and which canonical selects for `max_bead_count > 2` in
/// `makeStrategy`'s `optimal_width` local).
///
/// Canonical's `- 1` is one scaled unit = 1 nm in OrcaSlicer's coordinate
/// space; `1e-6` mm is the same 1 nm here (`docs/08_coordinate_system.md`).
/// Floored at 0.0 so a pathological near-zero width can't yield a negative
/// threshold.
///
/// Do NOT substitute [`ArachneParams::preferred_bead_width_outer`]: it is
/// canonical's `bead_width_0`, and the two are equal only while the outer and
/// inner line widths are configured identically (see
/// the canonical inner-width binding).
fn stitch_max_gap(params: &ArachneParams) -> f64 {
    (params.optimal_width - 1e-6).max(0.0)
}

/// Runs the full Arachne beading-strategy pipeline end to end over `polygons`,
/// producing the final, post-processed [`ExtrusionLine`] set.
///
/// Stage order: `preprocess_input_outline` -> `from_polygons` ->
/// `filter_central` -> `BeadingStrategyFactory::create_stack` ->
/// `assign_bead_counts` -> `propagate_beadings_upward` ->
/// `propagate_beadings_downward` -> `generate_toolpaths` (flattened across
/// insets) -> `stitch_extrusions` -> `simplify_toolpaths` ->
/// `remove_small_lines`.
///
/// # Honesty note
///
/// See this module's doc comment: no OrcaSlicer oracle backs this pipeline.
/// It only asserts that chaining the packet's own from-first-principles
/// stages together produces a self-consistent, deterministic result.
///
/// Deterministic (every composed stage is independently deterministic) and
/// panic-free — every fallible stage's error is mapped into
/// [`ArachnePipelineError`] via `?` rather than unwrapped.
pub fn run_arachne_pipeline(
    polygons: &[ExPolygon],
    params: &ArachneParams,
    is_initial_layer: bool,
) -> Result<(Vec<ExtrusionLine>, Vec<ExtrusionLine>), ArachnePipelineError> {
    let mut params = *params;
    params.is_initial_layer = is_initial_layer;
    let preprocess_params = PreprocessParams::default();
    let cleaned = preprocess_input_outline(polygons, &preprocess_params);
    if cleaned.is_empty() {
        return Err(ArachnePipelineError::EmptyAfterPreprocess);
    }

    // Packet 113c Step 3: `from_polygons` now builds the real interleaved
    // rib/spine topology directly (faithful `transferEdge`/`makeRib` port),
    // so the separate `build_quad_rib_topology` pass (packet 113b's
    // reflex-corner-only approximation) is no longer needed here.
    let mut graph = SkeletalTrapezoidationGraph::from_polygons(&cleaned)?;

    let beading_params = to_beading_factory_params(&params);
    let strategy = BeadingStrategyFactory::create_stack(&beading_params);
    // Canonical order (`SkeletalTrapezoidation::generateToolpaths`):
    // `updateIsCentral` (which derives the outer-edge filter from the
    // strategy) -> `filterCentral` -> `updateBeadCount` ->
    // `filterNoncentralRegions`. The strategy therefore has to exist before
    // the centrality filter runs.
    let centrality_params = to_centrality_params(&params, strategy.as_ref());
    filter_central(
        &mut graph,
        &centrality_params,
        beading_params.wall_transition_angle,
    );
    assign_bead_counts(&mut graph, strategy.as_ref())?;
    filter_noncentral_regions(&mut graph, strategy.as_ref());

    generate_transition_mids(&mut graph, strategy.as_ref());
    // Canonical `WallToolPaths::generate` hands `SkeletalTrapezoidation` a
    // fixed `transition_filter_dist` (100 mm) and the configured
    // `wall_transition_filter_deviation` as `allowed_filter_deviation`; the
    // latter is what `ArachneParams::transition_filter_dist` carries.
    filter_transition_mids(
        &mut graph,
        strategy.as_ref(),
        TRANSITION_FILTER_DIST_UNITS,
        params.transition_filter_dist * UNITS_PER_MM,
    );
    generate_all_transition_ends(&mut graph, strategy.as_ref());
    apply_transitions(&mut graph);
    generate_extra_ribs(&mut graph, strategy.as_ref());

    // Populate the `BeadingPropagation` side table BEFORE the propagation
    // passes, matching canonical's order (`SkeletalTrapezoidation.cpp`'s
    // `propagateBeadingsUpward` then `propagateBeadingsDownward`: the per-node
    // `setBeading(compute(dtb*2, bead_count))` loop runs, THEN upward
    // propagation, THEN downward propagation).
    //
    // Order matters and was previously inverted (populate ran last). Canonical
    // computes each node's beading from ITS OWN `bead_count` + thickness, then
    // propagates the resulting BEADING OBJECTS to nodes that have none. Running
    // populate last instead meant every node — including ones that only received
    // a *propagated* bead count from a thin neighbour — had its beading
    // (re)computed at its OWN, much larger, thickness. On a benchy hull's thick
    // medial spine that turned a thin node's `bead_count = 3` into
    // `compute(19.7mm, 3)` = `[0.4, 18.9, 0.4]` — a ~19mm-wide extruded "wall"
    // (43x the nozzle): the inner-wall over-extrusion defect.
    // Side-table reads in upward and downward propagation passes depend on this population pass running first.
    populate_beading_propagation(&mut graph, strategy.as_ref());

    propagate_beadings_upward(&mut graph);
    // Packet 113c Step 8b: thread the pipeline's *actual* configured
    // beading-propagation transition distance (`wall_transition_length`,
    // already converted to slicer units in `beading_params`) rather than
    // `propagate_beadings_downward`'s no-argument default — see
    // `propagation.rs`'s doc comments for why the frozen no-arg entry point
    // exists at all (every existing test call site invokes it directly) and
    // why this pipeline uses the richer variant instead.
    propagate_beadings_downward_with_transition_dist(
        &mut graph,
        beading_params.default_transition_length,
    );

    let max_gap = stitch_max_gap(&params);
    let mut final_lines = Vec::new();
    let mut inner_contour = Vec::new();
    for lines in generate_toolpaths(&graph, strategy.as_ref()) {
        let stitched = stitch_extrusions(lines, max_gap);
        // Canonical post-process order (WallToolPaths.cpp:679-699):
        // stitch → removeSmallLines → separateOutInnerContour → simplify → removeEmpty
        let without_small = remove_small_lines(
            stitched,
            params.min_length_factor,
            params.min_width,
            params.is_initial_layer,
            params.is_topmost_layer || params.is_bottom_layer,
        );
        let (toolpaths, mut group_inner_contour) = separate_out_inner_contour(without_small);
        let simplified = simplify_toolpaths(
            toolpaths,
            params.smallest_line_segment_squared,
            params.allowed_error_distance_squared,
            params.maximum_extrusion_area_deviation,
        );
        final_lines.extend(remove_empty_toolpaths(simplified));
        inner_contour.append(&mut group_inner_contour);
    }

    reorder_by_region_order(
        &mut final_lines,
        matches!(params.wall_sequence, WallSequence::OuterInner),
    );
    Ok((final_lines, inner_contour))
}

#[cfg(test)]
mod stitch_gap_tests {
    use super::*;

    /// Canonical `WallToolPaths::generate` stitches with `bead_width_x` — the
    /// INNER wall width (`stitchToolPaths(toolpaths, this->bead_width_x)`),
    /// which `makeStrategy(bead_width_0, bead_width_x, ...)` binds to the
    /// parameter `preferred_bead_width_inner`, i.e. this crate's
    /// `optimal_width`. It must NOT track `preferred_bead_width_outer`
    /// (canonical's `bead_width_0`).
    ///
    /// The two are equal under this codebase's default config (both 0.4mm), so
    /// this test deliberately drives them APART — a fixture that cannot vary
    /// the quantity under test is not a test of it. With the widths equal, the
    /// correct and incorrect operands are indistinguishable, which is exactly
    /// why the stitch-width operand mismatch survived unnoticed.
    #[test]
    fn stitch_gap_follows_inner_bead_width_not_outer() {
        let params = ArachneParams {
            optimal_width: 0.45,              // canonical bead_width_x (inner)
            preferred_bead_width_outer: 0.42, // canonical bead_width_0 (outer)
            ..ArachneParams::default()
        };

        let gap = stitch_max_gap(&params);

        assert!(
            (gap - (0.45 - 1e-6)).abs() < 1e-9,
            "stitch gap must be `optimal_width - 1e-6` (canonical `bead_width_x - 1`), got {gap}"
        );
        assert!(
            (gap - (0.42 - 1e-6)).abs() > 1e-9,
            "stitch gap must NOT be derived from `preferred_bead_width_outer` \
             (canonical `bead_width_0`), got {gap}"
        );
    }

    /// A near-zero configured width must not produce a negative threshold
    /// (which would make `closing_dist <= max_gap` unsatisfiable and the
    /// tiny-poly gate nonsensical).
    #[test]
    fn stitch_gap_is_floored_at_zero() {
        let params = ArachneParams {
            optimal_width: 0.0,
            ..ArachneParams::default()
        };
        assert_eq!(stitch_max_gap(&params), 0.0);
    }
}

#[cfg(test)]
mod centrality_outer_filter_tests {
    use super::*;

    /// Canonical `SkeletalTrapezoidation::updateIsCentral` derives its
    /// outer-edge filter from the BEADING STRATEGY:
    ///
    /// ```text
    /// coord_t outer_edge_filter_length = beading_strategy.getTransitionThickness(0) / 2;
    /// ```
    ///
    /// NOT from `wall_transition_filter_deviation` (canonical
    /// `allowed_filter_deviation`, a different quantity consumed by
    /// `filterTransitionMids`). The two coincide on this crate's defaults
    /// (both 0.1 mm), so this test drives them APART: with
    /// `print_thin_walls` on, `WideningBeadingStrategy` short-circuits
    /// `getTransitionThickness(0)` to `min_input_width`, which is
    /// `min_feature_size` — well away from the 0.1 mm config value.
    ///
    /// A pipeline that fed the config key to `filter_central` would pass the
    /// second assertion below; the canonical wiring fails it.
    #[test]
    fn centrality_outer_filter_follows_the_strategy_not_the_config_key() {
        let params = ArachneParams {
            print_thin_walls: true,
            min_feature_size: 0.3,
            transition_filter_dist: 0.1,
            ..ArachneParams::default()
        };
        let beading_params = to_beading_factory_params(&params);
        let strategy = BeadingStrategyFactory::create_stack(&beading_params);
        let centrality_params = to_centrality_params(&params, strategy.as_ref());

        let strategy_value = strategy.get_transition_thickness(0) / 2.0;
        let config_value = params.transition_filter_dist * UNITS_PER_MM;

        assert!(
            (centrality_params.transition_filter_dist - strategy_value).abs() < 1e-9,
            "centrality outer filter must be `strategy.get_transition_thickness(0) / 2` \
             (canonical `updateIsCentral`), got {} but the strategy reports {strategy_value}",
            centrality_params.transition_filter_dist
        );
        assert!(
            (centrality_params.transition_filter_dist - config_value).abs() > 1e-9,
            "centrality outer filter must NOT be `wall_transition_filter_deviation` \
             (`ArachneParams::transition_filter_dist`, canonical \
             `allowed_filter_deviation`); both were {} — the fixture failed to drive \
             the two apart",
            centrality_params.transition_filter_dist
        );
    }

    /// The same derivation with `print_thin_walls` off must land on
    /// `Redistribute`'s `case 0` branch (`minimum_variable_line_ratio *
    /// optimal_width_outer`), not on the config value. This is the branch the
    /// default stack takes, so it is the one every default-config slice uses.
    #[test]
    fn centrality_outer_filter_is_half_the_redistribute_zero_thickness() {
        let params = ArachneParams {
            preferred_bead_width_outer: 0.5,
            transition_filter_dist: 0.9, // deliberately far from the strategy value
            ..ArachneParams::default()
        };
        let beading_params = to_beading_factory_params(&params);
        let strategy = BeadingStrategyFactory::create_stack(&beading_params);
        let centrality_params = to_centrality_params(&params, strategy.as_ref());

        let expected = beading_params.minimum_variable_line_ratio
            * params.preferred_bead_width_outer
            * UNITS_PER_MM
            / 2.0;
        assert!(
            (centrality_params.transition_filter_dist - expected).abs() < 1e-9,
            "default-stack centrality filter must be \
             `minimum_variable_line_ratio * optimal_width_outer / 2` = {expected}, got {}",
            centrality_params.transition_filter_dist
        );
        assert!(
            (centrality_params.transition_filter_dist
                - params.transition_filter_dist * UNITS_PER_MM)
                .abs()
                > 1e-9,
            "the configured deviation (0.9 mm) must not reach the centrality filter"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{Point2, Polygon, UNITS_PER_MM};

    fn p(x: i64, y: i64) -> Point2 {
        Point2 { x, y }
    }

    fn expoly(points: Vec<Point2>) -> ExPolygon {
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    }

    /// A 10mm square. See `crates/slicer-core/tests/arachne_pipeline.rs` for
    /// why this needs to be considerably larger than the millimeter-scale
    /// "unit square" fixture other `skeletal_trapezoidation` golden tests use
    /// (that smaller square's medial-axis depth never clears
    /// `ArachneParams::default()`'s `optimal_width`, so every edge's bead
    /// count would come out `0` and `generate_toolpaths` would emit nothing).
    fn square_10mm() -> ExPolygon {
        let side_units = (10.0 * UNITS_PER_MM) as i64;
        expoly(vec![
            p(0, 0),
            p(side_units, 0),
            p(side_units, side_units),
            p(0, side_units),
        ])
    }

    #[test]
    fn run_arachne_pipeline_square_produces_lines() {
        let square = square_10mm();
        let result = run_arachne_pipeline(
            std::slice::from_ref(&square),
            &ArachneParams::default(),
            false,
        );
        let (lines, _inner_contour) = result.expect("10mm square should produce Ok(lines)");
        assert!(!lines.is_empty(), "expected at least one ExtrusionLine");
    }

    #[test]
    fn run_arachne_pipeline_is_deterministic() {
        let square = square_10mm();
        let params = ArachneParams::default();
        let (first, _) = run_arachne_pipeline(std::slice::from_ref(&square), &params, false)
            .expect("first run should succeed");
        let (second, _) = run_arachne_pipeline(std::slice::from_ref(&square), &params, false)
            .expect("second run should succeed");
        assert_eq!(first, second, "pipeline must be deterministic");
    }
}
