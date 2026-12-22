//! Shared, target-independent Arachne pipeline parameters.

use crate::perimeter_utils::WallSequence;

/// Parameters controlling the end-to-end Arachne pipeline.
///
/// Every distance/width field is in millimeters, matching this crate's other
/// pipeline-level parameter structs (e.g. `PreprocessParams`). Conversion to
/// the workspace's scaled-integer unit space (1 unit = 100 nm, see
/// `docs/08_coordinate_system.md`) happens internally when building
/// `BeadingFactoryParams`/`CentralityParams`, both of which are unit-space
/// APIs (`slicer_ir::UNITS_PER_MM` is the single conversion factor used
/// throughout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArachneParams {
    /// Nominal wall width (mm). Feeds `BeadingFactoryParams::optimal_width`
    /// (upstream's `preferred_bead_width_inner`, i.e. `bead_width_x`), and —
    /// via [`stitch_max_gap`] — this pipeline's `stitch_extrusions` gap
    /// threshold, matching canonical `stitchToolPaths`' `bead_width_x - 1`.
    pub optimal_width: f64,
    /// Target width for the outermost/innermost bead (mm). Feeds
    /// `BeadingFactoryParams::preferred_bead_width_outer` (upstream's
    /// `preferred_bead_width_outer`, i.e. `bead_width_0`).
    ///
    /// NOT the stitch gap threshold — canonical stitches with the INNER width;
    /// see [`stitch_max_gap`] and the canonical inner-width binding.
    pub preferred_bead_width_outer: f64,
    /// Maximum bead count `LimitedBeadingStrategy` will ever request from its
    /// parent.
    pub max_bead_count: u32,
    /// Gaussian decay radius (bead-count units, dimensionless) for
    /// `DistributedBeadingStrategy`.
    pub distribution_count: u32,
    /// The configured `wall_transition_filter_deviation` (mm). Canonical
    /// `WallToolPaths::generate` passes it to `SkeletalTrapezoidation` as
    /// `allowed_filter_deviation`: the line-width deviation
    /// `filter_transition_mids` may introduce when it dissolves a marginal
    /// bead-count region (the walk distance itself is the fixed
    /// `TRANSITION_FILTER_DIST_UNITS`, canonical's 100 mm). Also forwarded
    /// (converted to units) to `BeadingFactoryParams::transition_filter_dist`.
    ///
    /// NOT the centrality outer-edge filter: canonical derives that from the
    /// strategy (`getTransitionThickness(0) / 2`) — see `to_centrality_params`.
    pub transition_filter_dist: f64,
    /// Depth floor (mm) for `filter_central`'s stage 1: an edge whose deepest
    /// endpoint never reaches this distance from the boundary is never
    /// central.
    pub min_central_distance: f64,
    /// Length-factor multiplier for `remove_small_lines`'s removal threshold
    /// (`min_length_factor * min_width`).
    pub min_length_factor: f64,
    /// Nominal width (mm) used by `remove_small_lines`'s length threshold.
    pub min_width: f64,
    /// Gates whether `WideningBeadingStrategy` is wrapped into the composed
    /// stack at all (packet 112, Step 9C). Feeds
    /// `BeadingFactoryParams::print_thin_walls` verbatim. Maps to the
    /// `detect_thin_wall` config key; `false` (the default) means the
    /// decorator is literally absent from the stack, matching
    /// `BeadingFactoryParams::default()`'s own default.
    pub print_thin_walls: bool,
    /// Threshold (mm) below which `WideningBeadingStrategy` reports no beads
    /// at all. Feeds `BeadingFactoryParams::min_input_width` (converted to
    /// units). Maps to the `min_feature_size` config key.
    pub min_feature_size: f64,
    /// Minimum bead width (mm) `WideningBeadingStrategy` clamps its emitted
    /// bead up to in the `min_feature_size <= thickness < optimal_width`
    /// regime. Feeds `BeadingFactoryParams::min_output_width` (converted to
    /// units). Maps to the `min_bead_width` config key.
    pub min_bead_width: f64,
    /// Layer height (mm). Feeds `BeadingFactoryParams::layer_height`
    /// (converted to units), where `create_stack` uses it to convert the
    /// `optimal_width` / `preferred_bead_width_outer` spacings back to
    /// extrusion widths for the canonical middle-threshold denominators
    /// (`WallToolPaths::generate`'s
    /// `flow(frPerimeter).scaled_width()`-equivalent).
    pub layer_height: f64,
    /// Transition-ramp length (mm) for `DistributedBeadingStrategy`. Feeds
    /// `BeadingFactoryParams::default_transition_length` (converted to units).
    /// Maps to the `wall_transition_length` config key.
    pub wall_transition_length: f64,
    /// Transition angle (radians) used by beading strategies that reject a
    /// transition when the turn exceeds this angle. Converted from the
    /// `wall_transition_angle` config key (degrees) by
    /// `arachne_params_from_config`.
    pub wall_transition_angle: f64,
    /// Minimum bead width (mm) for the initial layer, overriding the general
    /// thin-wall clamp where the strategy supports layer-specific output.
    /// Maps to the `initial_layer_min_bead_width` config key.
    pub initial_layer_min_bead_width: f64,
    /// Inward offset (mm) applied to the outer wall's toolpath location by
    /// `OuterWallInsetBeadingStrategy`. Feeds
    /// `BeadingFactoryParams::outer_wall_offset` (converted to units). Maps
    /// to the `outer_wall_offset` config key.
    pub outer_wall_offset: f64,
    /// Whether this run corresponds to the initial layer, which lets layer-
    /// aware beading strategies override `min_output_width` with
    /// `initial_layer_min_bead_width`.
    pub is_initial_layer: bool,
    /// Whether this run corresponds to the bottom (first) layer of the print,
    /// used by layer-aware beading strategies for topmost-layer behavior
    /// handling (packet 152). Mechanical plumbing in Step 1; set by the
    /// pipeline in later steps.
    pub is_bottom_layer: bool,
    /// Whether this run corresponds to the topmost layer of the print, used by
    /// layer-aware beading strategies (packet 152, G3 topmost detection).
    /// Mechanical plumbing in Step 1; set by the pipeline in later steps.
    pub is_topmost_layer: bool,
    /// Squared distance gate (mm²) for `simplify_toolpaths`: segments shorter
    /// than this AND within `allowed_error_distance_squared` of the chord are
    /// removed. Sourced from `meshfix_maximum_resolution` (mm) squared.
    /// Maps to the `meshfix_maximum_resolution` config key.
    pub smallest_line_segment_squared: f64,
    /// Squared error distance gate (mm²) for `simplify_toolpaths`: the
    /// perpendicular distance threshold for the primary removal gate.
    /// Sourced from `meshfix_maximum_deviation` (mm) squared.
    /// Maps to the `meshfix_maximum_deviation` config key.
    pub allowed_error_distance_squared: f64,
    /// Area deviation threshold (mm²) for `simplify_toolpaths`'s
    /// near-colinear fast-path guard (`calculateExtrusionAreaDeviationError`).
    /// Maps to the `meshfix_maximum_extrusion_area_deviation` config key.
    pub maximum_extrusion_area_deviation: f64,
    /// Wall emission sequence, matching OrcaSlicer's configured perimeter order.
    pub wall_sequence: WallSequence,
}

impl Default for ArachneParams {
    /// Mirrors `BeadingFactoryParams::default()`'s registered-config defaults
    /// converted to millimeters (`optimal_width` = 0.4mm,
    /// `preferred_bead_width_outer` = 0.4mm, `max_bead_count` = 10 (the
    /// canonical even maximum mandated by OrcaSlicer's
    /// `WallToolPaths.cpp::generate` as `2 * inset_count`),
    /// `distribution_count` = 1, `transition_filter_dist` = 0.1mm — the
    /// factory's own `1000.0`-unit default), plus this pipeline's own
    /// post-process defaults: `min_central_distance` = 0.0mm (no floor,
    /// matching `CentralityParams::default()`),
    /// `min_length_factor` = 0.5 (matching OrcaSlicer's `removeSmallLines`
    /// default multiplier, also reused by this crate's own
    /// `tests/remove_small.rs`), `min_width` = 0.4mm (matching
    /// `optimal_width`). `print_thin_walls` = `detect_thin_wall` (`false`,
    /// parity-correct — see that field's own doc comment),
    /// `min_feature_size` = `min_feature_size` (0.1mm, the registered
    /// config default of `1000` units converted to mm), `min_bead_width` =
    /// 0.34mm (the registered canonical `85%` of the 0.4mm nozzle) — packet
    /// 112, Step 9C.
    fn default() -> Self {
        Self {
            optimal_width: 0.4,
            preferred_bead_width_outer: 0.4,
            max_bead_count: 10,
            distribution_count: 1,
            transition_filter_dist: 0.1,
            min_central_distance: 0.0,
            min_length_factor: 0.5,
            min_width: 0.4,
            print_thin_walls: false,
            min_feature_size: 0.1,
            min_bead_width: 0.34,
            // Canonical layer height default (0.2 mm), matching
            // `layer-planner-default`'s `layer_height`.
            layer_height: 0.2,
            wall_transition_length: 0.4,
            wall_transition_angle: 10.0_f64.to_radians(),
            initial_layer_min_bead_width: 0.34,
            outer_wall_offset: 0.0,
            is_initial_layer: false,
            is_bottom_layer: false,
            is_topmost_layer: false,
            // Distance-gate defaults for simplify_toolpaths (N13).
            // meshfix_maximum_resolution = 0.05mm, squared = 0.0025 mm².
            smallest_line_segment_squared: 0.0025,
            // meshfix_maximum_deviation = 0.005mm, squared = 0.000025 mm².
            allowed_error_distance_squared: 0.000025,
            // Canonical `meshfix_maximum_extrusion_area_deviation()` returns
            // `scaled<coord_t>(2.)`. That is a *scaled* quantity: canonical's
            // `calculateExtrusionAreaDeviationError` accumulates width x length
            // in scaled units, so the comparison is scaled-area against 2/s,
            // where s is canonical's scaling factor. In millimetres the gate is
            // therefore 2s = 2e-6 mm², not 2 and not 0.005.
            //
            // The previous value here was 0.005 with a comment asserting it was
            // canonical's "= 0.005 mm²" — roughly 2500x too permissive, against
            // a formula that was itself not canonical's (see
            // `calculate_extrusion_area_deviation_error`). Both are now ported.
            maximum_extrusion_area_deviation: 2e-6,
            wall_sequence: WallSequence::InnerOuter,
        }
    }
}
