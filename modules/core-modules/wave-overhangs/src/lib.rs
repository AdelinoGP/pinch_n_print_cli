//! Wave-overhang bridge-fill generator module.
//!
//! Holds `claim:bridge-fill` and implements `LayerModule::run_infill` for the
//! `Layer::Infill` stage. External bridge areas are filled with iteratively
//! propagated "wave" contours anchored on the solid material below, following
//! the `dennisklappe/OrcaSlicer-WaveOverhangs` fork's `WaveOverhangs.cpp`
//! (ported in [`generator`]).
//!
//! # Region pipeline
//!
//! 1. `external_bridge_areas = bridge_areas − internal_bridge_areas`
//! 2. `supported_fill = prev_layer_boundary ∩ (top_solid_fill ∪
//!    bottom_solid_fill ∪ sparse_infill_area)`
//! 3. `anchor_band = supported_fill ∩ expand(external, anchor_depth)`
//! 4. `wave_domain = external ∪ anchor_band`, per connected external component
//! 5. Waves are **forced** — holder selection is the enable. Any generator
//!    fallback signal (missing anchors, empty seeds, min-length filtering,
//!    iteration residual, empty output) routes that component to conventional
//!    rectilinear bridge fill instead. No component is ever silently dropped.
//! 6. Waves are emitted as `BridgeInfill`, order-locked with **one tag per
//!    connected wave domain**, anchor-first. Internal-qualified bridge polygons
//!    get **unlocked** rectilinear fallback under today's role mapping, each at
//!    its host-authored per-polygon angle.

#![warn(missing_docs)]
#![warn(unused_imports)]

mod generator;

use slicer_core::flow::{
    bridge_flow_factor, canonical_bridging_flow, line_width_to_spacing, resolve_role_width,
    BridgeFlowRequest, RoleWidthContext,
};
use slicer_core::polygon_ops::{
    clip_polylines, difference, intersection, offset, union, union_ex, OffsetJoinType,
};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
    Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::config_resolution::resolve_float;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::OrderLockAllocator;

use generator::{Polyline, WaveOutput, WaveParams};

/// Lowest speed factor the G-code emitter can represent (`resolve_feedrate`).
const MIN_SPEED_FACTOR: f32 = 0.05;
/// Highest speed factor the G-code emitter can represent (`resolve_feedrate`).
const MAX_SPEED_FACTOR: f32 = 5.0;
/// Speed factor applied to conventional rectilinear fallback paths.
const FALLBACK_SPEED_FACTOR: f32 = 1.0;
/// Canonical automatic anchor-depth cap, in millimetres.
const AUTO_ANCHOR_DEPTH_CAP_MM: f32 = 3.0;

/// Module error code for an unrepresentable wave speed factor.
const ERR_SPEED_FACTOR: u32 = 1;
/// Module error code for order-lock tag exhaustion.
const ERR_ORDER_LOCK_EXHAUSTED: u32 = 2;

/// Wave contour ordering strategy.
///
/// Mirrors the fork's `wave_overhang_pattern` enum. Unknown strings resolve to
/// [`WavePattern::Smart`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WavePattern {
    /// Choose per-contour ordering heuristically (fork default).
    #[default]
    Smart,
    /// Emit contours in monotonically increasing order.
    Monotonic,
    /// Alternate contour direction on each iteration.
    Zigzag,
}

impl WavePattern {
    /// Parse a manifest/config string into a [`WavePattern`].
    ///
    /// Unrecognised values fall back to [`WavePattern::Smart`], matching the
    /// manifest default.
    #[must_use]
    pub fn from_str_or_default(raw: &str) -> Self {
        match raw {
            "monotonic" => Self::Monotonic,
            "zigzag" => Self::Zigzag,
            _ => Self::Smart,
        }
    }
}

/// Wave-overhang bridge-fill generator.
///
/// Every field is resolved once in `from_config`; per-region overrides of the
/// `wave_overhang_*` keys are re-resolved per region in `run_infill`.
pub struct WaveOverhangs {
    /// Contour ordering strategy.
    pattern: WavePattern,
    /// Spacing between successive wave contours, in millimetres.
    line_spacing: f32,
    /// Overlap of the first wave contour into the adjacent perimeter, in mm.
    perimeter_overlap: f32,
    /// Minimum bridge-area width that still receives wave fill, in mm.
    minimum_width: f32,
    /// Minimum newly-covered area required to keep iterating, in mm^2.
    min_new_area: f32,
    /// Minimum emitted contour length, in mm. Shorter contours are dropped.
    min_length: f32,
    /// Iteration cap; `0` means unbounded.
    max_iterations: u32,
    /// Volumetric flow for wave extrusions, in mm^3/mm.
    flow_mm3_per_mm: f32,
    /// Print speed for wave extrusions, in mm/s.
    print_speed: f32,
    /// Depth the wave anchors into surrounding solid material, in mm.
    anchor_depth_mm: f32,
    /// Host bridge print speed, in mm/s.
    bridge_speed: f32,
    /// Resolved bridge extrusion line width, in mm.
    bridge_line_width: f32,
    /// Bridge flow ratio.
    bridge_flow: f32,
    /// Bridge fill density as a fraction (1.0 == the manifest's `100%`).
    bridge_density: f32,
    /// Nozzle diameter, in mm.
    nozzle_diameter: f32,
    /// Wall (perimeter) count of the enclosing region.
    wall_loops: u32,
    /// Layer height, in mm.
    layer_height: f32,
    /// Whether the printer profile enables thick (round-thread) bridges.
    thick_bridges: bool,
    /// Internal-bridge fill density as a fraction (1.0 == the manifest's `100%`).
    internal_bridge_density: f32,
    /// Internal-bridge flow ratio.
    internal_bridge_flow: f32,
    /// Whether internal bridges use the thick (round-thread) bridge model.
    thick_internal_bridges: bool,
}

impl WaveOverhangs {
    /// Returns the configured contour ordering strategy.
    #[must_use]
    pub fn pattern(&self) -> WavePattern {
        self.pattern
    }

    /// Returns the configured wave line spacing, in millimetres.
    #[must_use]
    pub fn line_spacing(&self) -> f32 {
        self.line_spacing
    }

    /// Returns the configured wave print speed, in mm/s.
    #[must_use]
    pub fn print_speed(&self) -> f32 {
        self.print_speed
    }

    /// Returns the configured iteration cap (`0` = unbounded).
    #[must_use]
    pub fn max_iterations(&self) -> u32 {
        self.max_iterations
    }
}

/// Per-region resolution of a `wave_overhang_*` integer key.
fn resolve_u32(region: &SliceRegionView, key: &str, fallback: u32) -> u32 {
    match region.config().and_then(|c| c.get(key)) {
        Some(ConfigValue::Int(v)) => (*v).max(0) as u32,
        Some(ConfigValue::Float(v)) => v.max(0.0) as u32,
        _ => fallback,
    }
}

/// Per-region resolution of a `wave_overhang_*` string key.
fn resolve_str(region: &SliceRegionView, key: &str, fallback: &str) -> String {
    match region.config().and_then(|c| c.get(key)) {
        Some(ConfigValue::String(v)) => v.clone(),
        _ => fallback.to_string(),
    }
}

/// Rotate a point about the origin by `(cos, sin)`.
#[inline]
fn rotate(p: Point2, cos: f64, sin: f64) -> Point2 {
    Point2 {
        x: (p.x as f64 * cos - p.y as f64 * sin).round() as i64,
        y: (p.x as f64 * sin + p.y as f64 * cos).round() as i64,
    }
}

/// Rotate a polygon set about the origin by `(cos, sin)`.
fn rotate_polys(polys: &[ExPolygon], cos: f64, sin: f64) -> Vec<ExPolygon> {
    polys
        .iter()
        .map(|exp| ExPolygon {
            contour: Polygon {
                points: exp
                    .contour
                    .points
                    .iter()
                    .map(|p| rotate(*p, cos, sin))
                    .collect(),
            },
            holes: exp
                .holes
                .iter()
                .map(|h| Polygon {
                    points: h.points.iter().map(|p| rotate(*p, cos, sin)).collect(),
                })
                .collect(),
        })
        .collect()
}

/// Conventional rectilinear bridge scanlines over `polys`.
///
/// Own copy of the rectilinear-infill precedent (ADR-0026 forbids sharing fill
/// implementations between modules). The scan direction comes from the host
/// (`bridge_orientation_deg` for external bridges, the per-polygon
/// `internal_bridge_angles_deg` for internal ones); this module never computes
/// a bridge angle itself.
fn rectilinear_scanlines(polys: &[ExPolygon], angle_deg: f32, spacing_units: f64) -> Vec<Polyline> {
    if polys.is_empty() || spacing_units <= 0.0 {
        return Vec::new();
    }
    let angle = f64::from(angle_deg).to_radians();
    let (sin, cos) = angle.sin_cos();
    // Rotate into a frame where the scan direction is +X.
    let rotated = rotate_polys(polys, cos, -sin);

    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for exp in &rotated {
        for p in &exp.contour.points {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
    }
    if min_x > max_x || min_y > max_y {
        return Vec::new();
    }

    let mut lines: Vec<Polyline> = Vec::new();
    let mut y = min_y as f64 + spacing_units / 2.0;
    while y < max_y as f64 {
        let yi = y.round() as i64;
        lines.push(vec![
            Point2 {
                x: min_x - 1,
                y: yi,
            },
            Point2 {
                x: max_x + 1,
                y: yi,
            },
        ]);
        y += spacing_units;
    }
    if lines.is_empty() {
        return Vec::new();
    }

    let clipped = clip_polylines(&lines, &rotated);
    // Rotate back into the layer frame.
    clipped
        .into_iter()
        .map(|pl| pl.into_iter().map(|p| rotate(p, cos, sin)).collect())
        .filter(|pl: &Polyline| pl.len() >= 2)
        .collect()
}

/// Build an `ExtrusionPath3D` from a polyline in scaled units.
fn to_path(
    pl: &Polyline,
    z: f32,
    width: f32,
    flow_factor: f32,
    role: ExtrusionRole,
    speed_factor: f32,
    order_lock: Option<u64>,
) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: pl
            .iter()
            .map(|p| {
                let (x, y) = p.to_mm();
                Point3WithWidth {
                    x,
                    y,
                    z,
                    width,
                    flow_factor,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                }
            })
            .collect(),
        role,
        speed_factor,
        tool_index: None,
        order_lock,
    }
}

/// Reorder wave fronts so that the path touching supported material prints
/// first (AC-4 "anchor-first").
///
/// The generator already emits levels outward from the seed, which sits on the
/// anchor; this is a deterministic safety net for assembly strategies that may
/// reorder. Relative order of the remaining paths is preserved.
fn anchor_first(paths: &mut Vec<Polyline>, supported_fill: &[ExPolygon]) {
    if paths.len() < 2 || supported_fill.is_empty() {
        return;
    }
    let touches =
        |pl: &Polyline| !clip_polylines(std::slice::from_ref(pl), supported_fill).is_empty();
    if touches(&paths[0]) {
        return;
    }
    if let Some(idx) = paths.iter().position(touches) {
        let anchored = paths.remove(idx);
        paths.insert(0, anchored);
    }
}

#[slicer_module]
impl LayerModule for WaveOverhangs {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required reads (config-scope-resolution plan): every key below is
        // declared in `wave-overhangs.toml`, so the bound view always holds
        // its registry default. A missing key is a contract violation, not a
        // fallback — `require_*` failures convert to fatal `ModuleError`s.
        let pattern =
            WavePattern::from_str_or_default(config.require_string("wave_overhang_pattern")?);
        let nozzle_diameter_mm = config.require_float("nozzle_diameter")?;
        // Packet 06 (AC-3): `bridge_line_width` is declared
        // `float_or_percent` with `base_key = "nozzle_diameter"` in the
        // manifest, so a bound view always holds it; a missing value is a
        // contract violation, not a fallback.
        let bridge_line_width =
            config.require_abs_value("bridge_line_width", nozzle_diameter_mm)? as f32;

        Ok(Self {
            pattern,
            line_spacing: config.require_float("wave_overhang_line_spacing")? as f32,
            perimeter_overlap: config.require_float("wave_overhang_perimeter_overlap")? as f32,
            minimum_width: config.require_float("wave_overhang_minimum_width")? as f32,
            min_new_area: config.require_float("wave_overhang_min_new_area")? as f32,
            min_length: config.require_float("wave_overhang_min_length")? as f32,
            max_iterations: config.require_int("wave_overhang_max_iterations")?.max(0) as u32,
            flow_mm3_per_mm: config.require_float("wave_overhang_flow_mm3_per_mm")? as f32,
            print_speed: config.require_float("wave_overhang_print_speed")? as f32,
            anchor_depth_mm: config.require_float("wave_overhang_anchor_depth_mm")? as f32,
            bridge_speed: config.require_float("bridge_speed")? as f32,
            bridge_line_width,
            bridge_flow: config.require_float("bridge_flow")? as f32,
            // Declared `float_or_percent` (default `"100%"`) with no
            // `base_key`, so the identity base 1.0 resolves a percent
            // magnitude to the fraction the generator consumes
            // (`"100%"` -> 1.0), mirroring `rectilinear-infill`.
            bridge_density: config.require_abs_value("bridge_density", 1.0)? as f32,
            nozzle_diameter: nozzle_diameter_mm as f32,
            wall_loops: config.require_int("wall_loops")?.max(0) as u32,
            layer_height: config.require_float("layer_height")? as f32,
            // Declared in this manifest because `ConfigView::from_declared`
            // whitelists by the module's own schema: an undeclared key can
            // never reach the guest, so the read below would always have
            // taken the fallback. Absence still means the flat-thread bridge
            // model, matching the host default.
            thick_bridges: config.require_bool("thick_bridges")?,
            internal_bridge_density: config.require_abs_value("internal_bridge_density", 1.0)?
                as f32,
            internal_bridge_flow: config.require_float("internal_bridge_flow")? as f32,
            thick_internal_bridges: config.require_bool("thick_internal_bridges")?,
        })
    }

    fn run_infill(
        &self,
        layer_index: u32,
        regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let mut locks = OrderLockAllocator::new();

        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            if !region.should_emit(ExtrusionRole::BridgeInfill) || region.bridge_areas().is_empty()
            {
                continue;
            }

            // ---- Speed factor (AC-7). Fatal, never a silent clamp. ----------
            let print_speed = resolve_float(region, "wave_overhang_print_speed", self.print_speed);
            let bridge_speed = resolve_float(region, "bridge_speed", self.bridge_speed);
            let speed_factor = if bridge_speed > 0.0 {
                print_speed / bridge_speed
            } else {
                f32::INFINITY
            };
            if !speed_factor.is_finite()
                || !(MIN_SPEED_FACTOR..=MAX_SPEED_FACTOR).contains(&speed_factor)
            {
                return Err(ModuleError::fatal(
                    ERR_SPEED_FACTOR,
                    format!(
                        "wave-overhangs: speed factor {speed_factor} \
                         (wave_overhang_print_speed {print_speed} mm/s / bridge_speed \
                         {bridge_speed} mm/s) is outside the representable range \
                         [{MIN_SPEED_FACTOR}, {MAX_SPEED_FACTOR}]"
                    ),
                ));
            }

            // ---- Flow / width (AC-7). Both are PER-POINT. -------------------
            let wave_width = self.nozzle_diameter;
            let layer_h = if region.effective_layer_height() > 0.0 {
                region.effective_layer_height()
            } else {
                self.layer_height
            };
            let wave_flow_key = resolve_float(
                region,
                "wave_overhang_flow_mm3_per_mm",
                self.flow_mm3_per_mm,
            );
            let wave_flow_factor = if wave_width > 0.0 && layer_h > 0.0 {
                wave_flow_key / (wave_width * layer_h)
            } else {
                1.0
            };

            // ---- Region partition (steps 1-4). ------------------------------
            // External remainder: every bridge polygon that is not a member of
            // `internal_bridge_areas`. The two sets are grouped into
            // `bridge_groups` below — one entry per internal polygon, plus this
            // external remainder — because the internal/external twins of the
            // bridging keys are selected per polygon, not per region.
            let external = difference(region.bridge_areas(), region.internal_bridge_areas());

            // The packet docs call this `prev_object_boundary`; the accessor
            // that actually exists is `prev_layer_boundary()` (object-scoped
            // since packet 243). Naming drift in the docs, not here.
            // Support geometry: top/bottom solid fill plus the converted
            // sparse islands (internal_solid_fill) — an island is 100% solid
            // material at this z, so wave crests may terminate on it exactly
            // as on any other solid fill.
            let solid_and_sparse = union(
                &union(
                    &union(region.top_solid_fill(), region.bottom_solid_fill()),
                    region.internal_solid_fill(),
                ),
                region.sparse_infill_area(),
            );
            let supported_fill = intersection(region.prev_layer_boundary(), &solid_and_sparse);

            let bridge_spacing_mm = canonical_bridging_flow(
                self.bridge_line_width,
                self.bridge_flow,
                self.nozzle_diameter,
            )
            .spacing_mm;
            let anchor_depth_cfg = resolve_float(
                region,
                "wave_overhang_anchor_depth_mm",
                self.anchor_depth_mm,
            );
            // Reproduces the generator's own canonical `anchors_size`
            // (`EXTERNAL_INFILL_MARGIN_MM.min(base_spacing * (wall_loops + 1))`).
            let anchors_size_mm =
                AUTO_ANCHOR_DEPTH_CAP_MM.min(bridge_spacing_mm * (self.wall_loops as f32 + 1.0));
            let anchor_depth = if anchor_depth_cfg > 0.0 {
                anchor_depth_cfg
            } else {
                // WHY the floor: the auto depth sets how far the anchor band
                // reaches into the supported fill, and the generator then
                // erodes the anchors by canonical `anchors_size` to build
                // `inset_anchors`. An auto depth equal to `anchors_size` --
                // which is exactly what the uncapped formula yields, since it
                // is the same expression -- leaves `inset_anchors` empty, so
                // seed generation finds no anchored start and every component
                // falls back to conventional rectilinear bridge fill (zero
                // waves out of the box). Flooring at
                // `anchors_size + base_spacing` guarantees at least one
                // base-spacing-wide ring of anchor survives the erosion.
                // `bridge_spacing_mm` is strictly positive, so the floor is
                // unconditionally the deeper of the two and is used directly.
                anchors_size_mm + bridge_spacing_mm
            };

            // ---- Generator parameters (per-region overrides applied). -------
            let params = WaveParams {
                line_spacing: resolve_float(
                    region,
                    "wave_overhang_line_spacing",
                    self.line_spacing,
                ),
                perimeter_overlap: resolve_float(
                    region,
                    "wave_overhang_perimeter_overlap",
                    self.perimeter_overlap,
                ),
                minimum_width: resolve_float(
                    region,
                    "wave_overhang_minimum_width",
                    self.minimum_width,
                ),
                min_new_area: resolve_float(
                    region,
                    "wave_overhang_min_new_area",
                    self.min_new_area,
                ),
                min_length: resolve_float(region, "wave_overhang_min_length", self.min_length),
                max_iterations: resolve_u32(
                    region,
                    "wave_overhang_max_iterations",
                    self.max_iterations,
                ),
                pattern: WavePattern::from_str_or_default(&resolve_str(
                    region,
                    "wave_overhang_pattern",
                    match self.pattern {
                        WavePattern::Smart => "smart",
                        WavePattern::Monotonic => "monotonic",
                        WavePattern::Zigzag => "zigzag",
                    },
                )),
                flow_width: wave_width,
                // The same `flow_factor` stamped on every emitted point below,
                // so the generator's trim inset and the emitter's deposited
                // bead width cannot drift apart.
                flow_ratio: wave_flow_factor,
                // FLOW-derived spacing, deliberately distinct from
                // `line_spacing` (canonical `overhang_flow.scaled_spacing()`).
                base_spacing: bridge_spacing_mm,
                wall_loops: self.wall_loops,
            };

            // ---- Conventional bridge fill parameters (fallback). ------------
            // A zero `bridge_line_width` is the unset sentinel, not a request
            // for a zero-width (non-extruding) bead: canonical bridge fill
            // falls back to a positive line width (`100%` of nozzle by
            // default). With `line_width: 0.0` the internal-bridge fallback
            // emitted paths whose every point carried width 0 and therefore
            // produced G1 moves with no E extrusion at all.
            let width_ctx = RoleWidthContext {
                line_width: self.nozzle_diameter,
                nozzle_diameter: self.nozzle_diameter,
                bridge_line_width: self.bridge_line_width,
                initial_layer_line_width: 0.0,
                outer_wall_line_width: 0.0,
                inner_wall_line_width: 0.0,
                top_surface_line_width: 0.0,
                internal_solid_infill_line_width: 0.0,
                sparse_infill_line_width: 0.0,
            };
            let bridge_width = resolve_role_width(
                ExtrusionRole::BridgeInfill,
                layer_index == 0,
                true,
                &width_ctx,
            );
            // Canonical `Fill::make_fills` picks the density and the thick /
            // thin bridging flow from the *internal* twins of these keys when
            // the surface is an internal bridge (`is_thick_bridge`,
            // `internal_bridge_density.get_abs_value(1.0)`).
            //
            // `bridge_areas` carries both the external bridge sites and the
            // qualified internal-bridge sites the host mirrored into
            // `internal_bridge_areas`, so the split is per polygon: membership
            // in `internal_bridge_areas` selects the internal twins and every
            // other polygon keeps the external ones. This is the same grouping
            // rectilinear-infill's `bridge_groups` builds; the region-wide
            // `is_internal_bridge` flag it replaces was always false in
            // production (ticket 152). Each internal polygon keeps its own
            // host-authored angle (`internal_bridge_angle_deg` falls back to
            // `bridge_orientation_deg` when the host sent none).
            let bridge_groups: Vec<(Vec<ExPolygon>, bool, f32)> =
                std::iter::once((external, false, region.bridge_orientation_deg()))
                    .chain(region.internal_bridge_areas().iter().enumerate().map(
                        |(index, area)| {
                            (
                                intersection(region.bridge_areas(), std::slice::from_ref(area)),
                                true,
                                region.internal_bridge_angle_deg(index),
                            )
                        },
                    ))
                    .collect();
            let z = region.z();

            // ---- Per bridge group: external remainder, then each internal
            // polygon. ------------------------------------------------------
            for (bridge, is_internal_bridge, bridge_angle_deg) in bridge_groups {
                let (bridge_density, thick_bridges, bridge_flow) = if is_internal_bridge {
                    (
                        self.internal_bridge_density,
                        self.thick_internal_bridges,
                        self.internal_bridge_flow,
                    )
                } else {
                    (self.bridge_density, self.thick_bridges, self.bridge_flow)
                };
                let group_spacing_mm = if thick_bridges {
                    canonical_bridging_flow(
                        self.bridge_line_width,
                        bridge_flow,
                        self.nozzle_diameter,
                    )
                    .spacing_mm
                } else {
                    line_width_to_spacing(bridge_width, layer_h).unwrap_or(bridge_width)
                };
                let group_spacing_units = if bridge_density > 0.0 {
                    generator::units(group_spacing_mm / bridge_density)
                } else {
                    0.0
                };
                let group_flow = bridge_flow_factor(
                    &width_ctx,
                    &BridgeFlowRequest {
                        flow_ratio: bridge_flow,
                        thick_bridges,
                        first_layer: layer_index == 0,
                        layer_height_mm: layer_h,
                    },
                );
                let group_role = if is_internal_bridge {
                    ExtrusionRole::InternalBridgeInfill
                } else {
                    ExtrusionRole::BridgeInfill
                };

                // Internal bridges sit over sparse infill, not over air, so the
                // wave generator's anchor domain does not apply: they take the
                // unlocked rectilinear fill at their own host-authored angle
                // (canonical `bridge_over_infill` -> `stInternalBridge`).
                if is_internal_bridge {
                    for pl in rectilinear_scanlines(&bridge, bridge_angle_deg, group_spacing_units)
                    {
                        output
                            .push_solid_path(to_path(
                                &pl,
                                z,
                                bridge_width,
                                group_flow,
                                group_role.clone(),
                                FALLBACK_SPEED_FACTOR,
                                None,
                            ))
                            .map_err(ModuleError::from)?;
                    }
                    continue;
                }

                // ---- Per connected external component. ----------------------
                for component in union_ex(&bridge) {
                    let component_slice = std::slice::from_ref(&component);
                    let band = intersection(
                        &supported_fill,
                        &offset(component_slice, anchor_depth, OffsetJoinType::Round, 0.0),
                    );
                    let wave_domain = union(component_slice, &band);

                    let WaveOutput {
                        mut paths,
                        filled: _,
                        fallbacks,
                    } = generator::generate(&wave_domain, &supported_fill, &params);
                    // Any fallback signal forces conventional bridge fill for this
                    // component; the reasons are kept on `WaveOutput` for tests and
                    // future diagnostics.

                    let waves_usable = fallbacks.is_empty() && !paths.is_empty();
                    if waves_usable {
                        anchor_first(&mut paths, &supported_fill);
                        // One order-lock tag per connected wave domain: the whole
                        // wave prints as a single unbreakable ordered run.
                        let tag = locks.allocate().ok_or_else(|| {
                            ModuleError::fatal(
                                ERR_ORDER_LOCK_EXHAUSTED,
                                "wave-overhangs: order-lock tag space exhausted",
                            )
                        })?;
                        for pl in &paths {
                            output
                                .push_solid_path(to_path(
                                    pl,
                                    z,
                                    wave_width,
                                    wave_flow_factor,
                                    ExtrusionRole::BridgeInfill,
                                    speed_factor,
                                    Some(tag),
                                ))
                                .map_err(ModuleError::from)?;
                        }
                        continue;
                    }

                    // Fallback: conventional rectilinear bridge fill, unlocked.
                    // Every nonempty external component reaches this branch when
                    // waves are impossible, so no component is silently dropped.
                    for pl in rectilinear_scanlines(
                        component_slice,
                        bridge_angle_deg,
                        group_spacing_units,
                    ) {
                        output
                            .push_solid_path(to_path(
                                &pl,
                                z,
                                bridge_width,
                                group_flow,
                                group_role.clone(),
                                FALLBACK_SPEED_FACTOR,
                                None,
                            ))
                            .map_err(ModuleError::from)?;
                    }
                }
            }
        }
        Ok(())
    }
}

// Out-of-line property module. The two separate gates are load-bearing: the
// default build never compiles it, and the feature alone (without a test
// build) cannot pull Proptest or the property engine into a normal graph.
// `cargo xtask check-literals` does not follow this declaration — see the
// file's own literal-review note.
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
