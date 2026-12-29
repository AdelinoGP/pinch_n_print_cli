// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillGyroid.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Gyroid TPMS sparse infill generator module.
//!
//! Implements `LayerModule::run_infill` for the `Layer::Infill` stage.
//! Generates Gyroid triply periodic minimal surface wave patterns that vary
//! with layer Z height, producing interlocking waves between layers.
//!
//! Algorithm adapted from OrcaSlicer FillGyroid.cpp:
//! 1. Compute z phase: z_sin = sin(z / scale), z_cos = cos(z / scale)
//! 2. Choose orientation: vertical if |z_sin| <= |z_cos|, else horizontal
//! 3. Rotate the input ExPolygon by `-(base_angle + CorrectionAngle)` so wave
//!    generation can run axis-aligned in the rotated frame
//! 4. Adaptively sample one period of the Gyroid curve f(x) in the rotated frame
//! 5. Tile wave periods across the rotated bounding box (snapped via
//!    `align_to_grid` to a `2π × scale_factor` grid for phase coherence across
//!    layers, expanded by 10 × spacing for edge coverage)
//! 6. Rotate the emitted wave points back by `+(base_angle + CorrectionAngle)`
//!    and emit raw (no clipping — the `infill-linker` module post-processes
//!    the raw waves; packet 133, TASK-258)
//! 7. Convert to ExtrusionPath3D with the role chosen by the dispatcher
//!    (`SparseInfill` for sparse-fill; `Top/Bottom/BridgeSolidInfill` when
//!    the dispatcher explicitly routes those claims to gyroid — opt-in)

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::flow::{
    bridge_flow_factor, canonical_bridging_flow, line_width_to_spacing, resolve_role_width,
    BridgeFlowRequest, RoleWidthContext,
};
use slicer_core::narrow_solid::{
    raw_emitter_clip_domain, split_solid_surface, NarrowSplit, SplitBranch,
};
use slicer_core::polygon_ops::union_ex;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
    Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::concentric_internal::{fill_concentric_internal, ConcentricInternalParams};
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use slicer_sdk::OrderLockAllocator;

use std::f64::consts::{FRAC_PI_2, PI};

use slicer_core::polygon_ops::{difference, intersection};

/// Split sparse emission into combined thick areas (scaled by
/// `sparse_infill_height_mm / effective_layer_height`) and uncombined
/// remainders, excluding `sparse_infill_void_areas`.
fn sparse_emission_parts(region: &SliceRegionView) -> Vec<(ExPolygon, f32)> {
    let sparse = region.sparse_infill_area();
    if sparse.is_empty() {
        return Vec::new();
    }
    let void = region.sparse_infill_void_areas();
    let combined = region.combined_sparse_infill_areas();
    let height_scale = match (
        region.sparse_infill_height_mm(),
        region.effective_layer_height(),
    ) {
        (Some(height), effective)
            if height.is_finite() && height > 0.0 && effective.is_finite() && effective > 0.0 =>
        {
            height / effective
        }
        _ => 1.0,
    };
    let combined_in_sparse = if combined.is_empty() {
        Vec::new()
    } else {
        let clipped = intersection(sparse, combined);
        if void.is_empty() {
            clipped
        } else {
            difference(&clipped, void)
        }
    };
    let mut parts: Vec<(ExPolygon, f32)> = combined_in_sparse
        .into_iter()
        .map(|polygon| (polygon, height_scale))
        .collect();
    let mut remainder = sparse.to_vec();
    if !combined.is_empty() {
        remainder = difference(&remainder, combined);
    }
    if !void.is_empty() {
        remainder = difference(&remainder, void);
    }
    parts.extend(remainder.into_iter().map(|polygon| (polygon, 1.0)));
    parts
}

/// Density adjustment factor matching OrcaSlicer's DensityAdjust constant.
/// This scales the effective density to produce correct fill weight percentage.
// OrcaSlicer: DensityAdjust = 2.44
const DENSITY_ADJUST: f64 = 2.44;

/// Solid shell roles are emitted at full density, independently of
/// `sparse_infill_density` — canonical `group_fills` (`Fill.cpp`) fixes
/// `stInternalSolid` at `100.f` and defaults both surface densities to 100%.
/// Until packet `orca-feature-gaps_14_top-bottom-surface-keys` declares
/// `top_surface_density` / `bottom_surface_density` here, the exposed shells
/// use this constant; the per-role keys replace it at that point.
const SOLID_DENSITY: f32 = 1.0;

/// Correction angle applied to the infill rotation (degrees).
/// Matches OrcaSlicer CorrectionAngle = -45.
// OrcaSlicer: CorrectionAngle = -45
const CORRECTION_ANGLE_DEG: f64 = -45.0;

/// Tolerance for adaptive curve sampling (in normalized gyroid units).
/// Matches OrcaSlicer PatternTolerance = 0.2.
// OrcaSlicer: PatternTolerance = 0.2
const PATTERN_TOLERANCE: f64 = 0.2;

/// Module-local fatal error code: `object_bounds` returned `HostUnavailable`.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;
/// Module-local fatal error code: the resolved width produced non-positive
/// spacing (canonical `FlowErrorNegativeSpacing`).
const ERR_NEGATIVE_SPACING: u32 = 2;
/// Module-local fatal error code: the order-lock allocator is exhausted.
const ERR_ORDER_LOCK_EXHAUSTED: u32 = 3;
/// Module-local fatal error code: a percent `seam_gap` reached the module.
const ERR_SEAM_GAP_PERCENT: u32 = 4;
/// Module-local fatal error code: the Arachne wall generator failed.
const ERR_ARACHNE_FAILED: u32 = 5;

/// Gyroid TPMS infill generator.
///
/// Produces sinusoidal wave-based fill patterns using the Gyroid minimal surface
/// equation sin(x)cos(y) + sin(y)cos(z) + sin(z)cos(x) = 0.
/// Wave patterns vary with layer Z, producing strong interlocking 3D structure.
pub struct GyroidInfill {
    /// Infill density (fraction 0.0 to 1.0; read from the canonical percent
    /// key `sparse_infill_density` and divided by 100).
    density: f32,
    /// Base infill angle in degrees.
    base_angle: f32,
    /// Sparse-role line width in millimeters.
    line_width: f32,
    /// Resolved role-width inputs. The per-role width is chosen at emit time
    /// from the emitted role (wayfinder ticket 127).
    width_context: RoleWidthContext,
    /// External bridge density, expressed as a fraction of full density.
    bridge_density: f32,
    /// Internal bridge density, expressed as a fraction of full density.
    internal_bridge_density: f32,
    /// External bridge flow ratio.
    bridge_flow_ratio: f32,
    /// Internal bridge flow ratio.
    internal_bridge_flow_ratio: f32,
    /// Whether external bridges use the round-thread flow model.
    thick_bridges: bool,
    /// Whether internal bridges use the round-thread flow model.
    thick_internal_bridges: bool,
    /// Sparse multiline count (`fill_multiline`, canonical `FillParams.multiline`).
    fill_multiline: i64,
    /// Canonical `align_infill_direction_to_model` (host key, default false).
    align_infill_direction_to_model: bool,
    /// Host-published per-object model rotation in degrees.
    model_rotation_deg: f32,
    /// Canonical `detect_narrow_internal_solid_infill`: split every
    /// internal-solid area into a normal part and a narrow part filled with
    /// `FillConcentricInternal`.
    detect_narrow_internal_solid_infill: bool,
    /// Canonical `seam_gap` in millimetres (canonical `Layer::make_fills`
    /// `loop_clipping`), applied to every concentric loop end.
    seam_gap: f64,
}

/// Maps a top/bottom shell depth index to the emitted extrusion role.
///
/// Depth 0 is the exposed surface (keeps `exposed` — Top/BottomSolidInfill);
/// any deeper shell layer (index ≥ 1) is `InternalSolidInfill`. A `None` index
/// is treated as the exposed surface to preserve legacy behaviour.
fn solid_fill_role(shell_index: Option<u8>, exposed: ExtrusionRole) -> ExtrusionRole {
    match shell_index {
        Some(0) | None => exposed,
        Some(_) => ExtrusionRole::InternalSolidInfill,
    }
}

impl GyroidInfill {
    /// Returns the configured infill density.
    pub fn density(&self) -> f32 {
        self.density
    }

    /// Returns the configured line width.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }
}

/// Clip raw (constant-width) gyroid paths to the module-side normal boundary.
///
/// `clip_polylines` works on centre lines, so each surviving polyline is rebuilt
/// with the template path's constant width, flow factor and role (gyroid paths
/// carry one width per path).
fn clip_paths_to_domain(paths: Vec<ExtrusionPath3D>, domain: &[ExPolygon]) -> Vec<ExtrusionPath3D> {
    let mut clipped_paths = Vec::new();
    for path in paths {
        if path.points.len() < 2 {
            continue;
        }
        let template = path.points[0];
        let centreline: Vec<Point2> = path
            .points
            .iter()
            .map(|point| Point2::from_mm(point.x, point.y))
            .collect();
        for polyline in
            slicer_core::polygon_ops::clip_polylines(std::slice::from_ref(&centreline), domain)
        {
            if polyline.len() < 2 {
                continue;
            }
            let points = polyline
                .iter()
                .map(|point| {
                    let (x, y) = point.to_mm();
                    Point3WithWidth {
                        x,
                        y,
                        z: template.z,
                        width: template.width,
                        flow_factor: template.flow_factor,
                        overhang_quartile: None,
                        dist_to_top_mm: 0.0,
                        overhang_distance_mm: None,
                    }
                })
                .collect();
            clipped_paths.push(ExtrusionPath3D {
                points,
                ..path.clone()
            });
        }
    }
    clipped_paths
}

/// Read `detect_narrow_internal_solid_infill` per region (canonical reads
/// `layerm->region().config().detect_narrow_internal_solid_infill`), falling
/// back to the module-level value when the region carries no view. A non-bool
/// value is fatal and names the key (`ConfigView::require_bool`).
fn read_detect_narrow(region: &SliceRegionView, fallback: bool) -> Result<bool, ModuleError> {
    match region.config() {
        Some(view) if view.get("detect_narrow_internal_solid_infill").is_some() => {
            Ok(view.require_bool("detect_narrow_internal_solid_infill")?)
        }
        _ => Ok(fallback),
    }
}

/// Read `seam_gap` in millimetres, rejecting every percent spelling that
/// reaches a module (canonical `Layer::make_fills` passes the resolved absolute
/// millimetres).
fn read_seam_gap(config: &ConfigView) -> Result<f64, ModuleError> {
    if let Some(raw) = config.get("seam_gap") {
        let percent_error = || {
            ModuleError::fatal(
                ERR_SEAM_GAP_PERCENT,
                "gyroid-infill: seam_gap percent value reached the module; expected absolute millimetres after expansion",
            )
        };
        match raw {
            ConfigValue::FloatOrPercent {
                is_percent: true, ..
            } => return Err(percent_error()),
            ConfigValue::Percent(_) => return Err(percent_error()),
            ConfigValue::String(text) if text.trim().ends_with('%') => return Err(percent_error()),
            _ => {}
        }
    }
    config.require_float("seam_gap").map_err(|err| {
        ModuleError::fatal(
            ERR_SEAM_GAP_PERCENT,
            format!("gyroid-infill: invalid seam_gap: {err}"),
        )
    })
}

/// Per-region `seam_gap`, falling back to the module value.
fn read_region_seam_gap(region: &SliceRegionView, fallback: f64) -> Result<f64, ModuleError> {
    match region.config() {
        Some(view) if view.get("seam_gap").is_some() => read_seam_gap(view),
        _ => Ok(fallback),
    }
}

/// Fill the narrow part of one region with canonical `FillConcentricInternal`
/// (spec D4) and publish the bucket.
///
/// One order-lock tag per narrow ExPolygon: canonical
/// `FillConcentricInternal::no_sort()` is an atomic authored sequence
/// (ADR-0062). `seam_origin` is the object's XY bbox centre — canonical
/// `last_pos = (0, 0)` in the centred object frame — which the caller resolves
/// through `slicer_sdk::host::object_bounds` (a missing read is fatal; spec D4,
/// AC-N3). This fill performs no host read.
#[allow(clippy::too_many_arguments)]
fn emit_concentric_narrow(
    seam_origin: Point2,
    narrow: &[ExPolygon],
    spacing_mm: f64,
    layer_height_mm: f64,
    nozzle_mm: f64,
    seam_gap_mm: f64,
    z: f32,
    locks: &mut OrderLockAllocator,
    output: &mut InfillOutputBuilder,
) -> Result<(), ModuleError> {
    if narrow.is_empty() {
        return Ok(());
    }
    for expolygon in narrow {
        let tag = locks.allocate().ok_or_else(|| {
            ModuleError::fatal(
                ERR_ORDER_LOCK_EXHAUSTED,
                "gyroid-infill: order-lock tag space exhausted",
            )
        })?;
        let params = ConcentricInternalParams {
            spacing_mm,
            layer_height_mm,
            nozzle_diameter_mm: nozzle_mm,
            loop_clipping_mm: seam_gap_mm,
            seam_origin,
            z,
        };
        let paths = fill_concentric_internal(expolygon, &params).map_err(|message| {
            ModuleError::fatal(
                ERR_ARACHNE_FAILED,
                format!("gyroid-infill: concentric internal fill failed: {message}"),
            )
        })?;
        for path in paths {
            let mut path = path;
            path.order_lock = Some(tag);
            let _ = output.push_solid_path(path);
        }
    }
    let _ = output.push_narrow_internal_solid_fill(narrow.to_vec());
    Ok(())
}

#[slicer_module]
impl LayerModule for GyroidInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Canonical `sparse_infill_density` is coPercent (default 20 = 20%);
        // resolve the literal percent against base 100 and divide by 100 to
        // recover the density fraction. (Wayfinder ticket 107 standardised
        // the key to Orca's name and percent representation.) The registry
        // seeds every declared key's default into a bound view, so an absent
        // key is a contract violation, not a configurable fallback (packet 06
        // fail-closed semantics; mirrors arachne-perimeters).
        let density = config.require_abs_value("sparse_infill_density", 100.0)? as f32 / 100.0;

        // Canonical `infill_direction` (Orca `coFloat`, default 45).
        let base_angle = config.require_float("infill_direction")? as f32;

        // Packet 05 (MX-022): the declared per-extruder nozzle is the single
        // from-config base for the width context and both absolute-width reads.
        let nozzle_diameter = config.require_float("nozzle_diameter")?;

        let width = |key: &str, fallback: f32| match config.get(key) {
            Some(ConfigValue::Float(w)) => *w as f32,
            Some(ConfigValue::Int(w)) => *w as f32,
            _ => fallback,
        };

        // Wayfinder ticket 127: the role-width context carries every declared
        // width input, so each emitted role resolves its own width at emit
        // time (`resolve_role_width`). Before this ticket only the sparse
        // width was read and the other four declarations were inert.
        let width_context = RoleWidthContext {
            // Packet 185 (AC-5): absent `line_width` is the canonical
            // auto-0 sentinel (1.125 × nozzle), not the legacy 0.4 mm.
            line_width: width("line_width", 0.0),
            nozzle_diameter: nozzle_diameter as f32,
            // Packet 06 (AC-3): both keys are declared
            // `float_or_percent` with `base_key = "nozzle_diameter"`
            // in the manifest, so a bound view always holds them;
            // a missing value is a contract violation, not a fallback.
            bridge_line_width: config.require_abs_value("bridge_line_width", nozzle_diameter)?
                as f32,
            initial_layer_line_width: config
                .require_abs_value("initial_layer_line_width", nozzle_diameter)?
                as f32,
            sparse_infill_line_width: width("sparse_infill_line_width", 0.0),
            internal_solid_infill_line_width: width("internal_solid_infill_line_width", 0.0),
            top_surface_line_width: width("top_surface_line_width", 0.0),
            ..Default::default()
        };

        let line_width =
            resolve_role_width(ExtrusionRole::SparseInfill, false, false, &width_context);

        // Canonical bridge density/flow family (wayfinder ticket 127).
        // `bridge_density` / `internal_bridge_density` are coPercent upstream;
        // resolving against base 1.0 returns the fraction directly.
        let bridge_density = config.require_abs_value("bridge_density", 1.0)? as f32;
        let internal_bridge_density =
            config.require_abs_value("internal_bridge_density", 1.0)? as f32;
        let bridge_flow_ratio = config.require_float("bridge_flow")? as f32;
        let internal_bridge_flow_ratio = config.require_float("internal_bridge_flow")? as f32;
        let thick_bridges = config.require_bool("thick_bridges")?;
        let thick_internal_bridges = config.require_bool("thick_internal_bridges")?;

        let detect_narrow_internal_solid_infill =
            config.require_bool("detect_narrow_internal_solid_infill")?;
        let seam_gap = read_seam_gap(config)?;

        Ok(Self {
            density,
            base_angle,
            line_width,
            width_context,
            bridge_density,
            internal_bridge_density,
            bridge_flow_ratio,
            internal_bridge_flow_ratio,
            thick_bridges,
            thick_internal_bridges,
            fill_multiline: config.require_int("fill_multiline")?,
            align_infill_direction_to_model: config
                .get_bool("align_infill_direction_to_model")
                .unwrap_or(false),
            model_rotation_deg: config
                .get_float("model_rotation_deg")
                .map(|value| value as f32)
                .unwrap_or(0.0),
            detect_narrow_internal_solid_infill,
            seam_gap,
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
        // Sparse paths carry the neutral speed factor: the emitted feedrate is
        // the host FeedrateConfig::sparse_infill_speed decision (the same raw
        // `sparse_infill_speed` key this module used to divide against a
        // private BASE_SPEED, which double-counted user-set values through the
        // shared source). Wayfinder ticket 114 retired the module-side factor
        // base; the host owns the role speed, matching rectilinear-infill.
        let speed_factor = 1.0;
        let first_layer = layer_index == 0;
        // Packet 64: one invocation-wide order-lock allocator, so every narrow
        // ExPolygon's concentric loops get a distinct ADR-0062 tag.
        let mut locks = OrderLockAllocator::new();

        // Per-role per-polygon emit (Q3 + Q5 partition contract): the host
        // pre-partitions every region's wall-inset into five pairwise-disjoint
        // canonical fill polygons (`sparse_infill_area`, `top_solid_fill`,
        // `bottom_solid_fill`, `internal_solid_fill`, `bridge_areas`) with
        // precedence bridge > bottom > top > internal > sparse. Each role
        // emits over its own polygon — zero polygon math, zero per-region
        // role-pick. Per-region `sparse_infill_density` / `line_width`
        // overrides (packet 131 / TASK-256) are read through
        // `slicer_sdk::config_resolution` and forwarded to each
        // `fill_expolygon` call below.
        // See `crates/slicer-runtime/src/region_partition.rs`.
        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            let z = region.z();

            // Per-region config resolution (packet 131 / TASK-256):
            // fall back to module-global defaults when the per-region view
            // is absent or the key is not declared. The density key is the
            // canonical percent `sparse_infill_density`; `resolve_percent_float`
            // returns the fraction.
            let region_density = slicer_sdk::config_resolution::resolve_percent_float(
                region,
                "sparse_infill_density",
                self.density,
            );

            // A per-region base/bridge width override remains the fallback for
            // role widths whose dedicated setting is unset (rectilinear-infill
            // precedent, packet 131).
            let mut region_width_context = self.width_context;
            region_width_context.line_width = slicer_sdk::config_resolution::resolve_float(
                region,
                "line_width",
                self.width_context.line_width,
            );
            region_width_context.bridge_line_width = slicer_sdk::config_resolution::resolve_float(
                region,
                "bridge_line_width",
                self.width_context.bridge_line_width,
            );
            // Packet 05 (MX-022): read the declared region nozzle directly;
            // generic SDK width resolvers are not substitutes for this read.
            region_width_context.nozzle_diameter = region
                .config()
                .and_then(|c| c.get_float("nozzle_diameter"))
                .map(|value| value as f32)
                .unwrap_or(self.width_context.nozzle_diameter);
            let layer_height = region.effective_layer_height();
            let fill_multiline = slicer_sdk::config_resolution::resolve_int(
                region,
                "fill_multiline",
                self.fill_multiline,
            )
            .max(1) as u32;
            let region_angle_deg = self.base_angle as f64
                + if slicer_sdk::config_resolution::resolve_bool(
                    region,
                    "align_infill_direction_to_model",
                    self.align_infill_direction_to_model,
                ) {
                    slicer_sdk::config_resolution::resolve_float(
                        region,
                        "model_rotation_deg",
                        self.model_rotation_deg,
                    ) as f64
                } else {
                    0.0
                };

            // `gate_role` decides ownership (claim) and `role` is the emitted
            // label. Each bucket is now gated on the role it emits (top,
            // bottom and internal solid each have their own claim).
            //
            // Wayfinder ticket 127: density, spacing base, extrusion width and
            // flow factor are per-role. `spacing_base_mm` is the canonical
            // `Fill::params.spacing` analogue (gyroid's wave period base):
            // `Fill::params.flow.spacing()` for solid/sparse and the bridging
            // flow spacing for bridges — never the raw line width.
            // `width_mm` is the emitted stroke width, and `flow_factor` the
            // emitter's volume multiplier.
            #[allow(clippy::too_many_arguments)]
            let emit_polys = |polys: &[ExPolygon],
                              role: ExtrusionRole,
                              gate_role: ExtrusionRole,
                              density: f32,
                              spacing_base_mm: f32,
                              width_mm: f32,
                              flow_factor: f32,
                              push_solid: bool,
                              base_angle_deg: f64,
                              multiline: u32,
                              multiline_spacing_mm: f64,
                              output: &mut InfillOutputBuilder| {
                if polys.is_empty() || !region.should_emit(gate_role) {
                    return;
                }
                for expoly in polys {
                    let mut paths = self.fill_expolygon(
                        expoly,
                        z,
                        speed_factor,
                        density,
                        spacing_base_mm,
                        width_mm,
                        flow_factor,
                        base_angle_deg,
                        multiline,
                        multiline_spacing_mm,
                    );
                    for path in &mut paths {
                        path.role = role.clone();
                    }
                    for path in paths {
                        if push_solid {
                            let _ = output.push_solid_path(path);
                        } else {
                            let _ = output.push_sparse_path(path);
                        }
                    }
                }
            };

            // ── Packet 64: narrow internal-solid split (canonical
            // `group_fills` → `split_solid_surface`, `Fill/Fill.cpp`) ────────
            //
            // The split domain is `union_ex` of every polygon this holder emits
            // as `InternalSolidInfill`: the top and bottom buckets when their
            // shell index ≥ 1, plus the whole internal-solid bucket. Gyroid's
            // canonical pattern is not line-based, so it takes the geometric
            // core branch (spec D2). Exposed depth-0 shells are never split.
            let internal_role = ExtrusionRole::InternalSolidInfill;
            let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
            let bottom_role = solid_fill_role(
                region.bottom_shell_index(),
                ExtrusionRole::BottomSolidInfill,
            );
            let detect_narrow =
                read_detect_narrow(region, self.detect_narrow_internal_solid_infill)?;
            let narrow_split: Option<(NarrowSplit, f64, Point2)> = if detect_narrow
                && region.should_emit(internal_role.clone())
            {
                let mut domain: Vec<ExPolygon> = Vec::new();
                if top_role == internal_role {
                    domain.extend(region.top_solid_fill().iter().cloned());
                }
                if bottom_role == internal_role {
                    domain.extend(region.bottom_solid_fill().iter().cloned());
                }
                domain.extend(region.internal_solid_fill().iter().cloned());
                if domain.is_empty() {
                    None
                } else {
                    let width = resolve_role_width(
                        internal_role.clone(),
                        first_layer,
                        false,
                        &region_width_context,
                    );
                    let spacing_mm = line_width_to_spacing(width, layer_height).map_err(|err| {
                        ModuleError::fatal(ERR_NEGATIVE_SPACING, format!("gyroid-infill: {err}"))
                    })?;
                    let split = split_solid_surface(
                        &union_ex(&domain),
                        f64::from(spacing_mm),
                        SplitBranch::GeometricCore,
                    );
                    if split.narrow.is_empty() {
                        None
                    } else {
                        // Resolve the seam origin before emitting anything:
                        // canonical `last_pos = (0, 0)` in the centred
                        // object frame is the object's XY bbox centre in
                        // world millimetres, and a missing bounds read must
                        // abort with no paths and no bucket (AC-N3).
                        let bounds =
                            slicer_sdk::host::object_bounds(region.object_id()).map_err(|err| {
                                ModuleError::fatal(
                                    ERR_OBJECT_BOUNDS_UNAVAILABLE,
                                    format!(
                                        "gyroid-infill: object_bounds unavailable for {}: {err}",
                                        region.object_id()
                                    ),
                                )
                            })?;
                        let seam_origin = Point2::from_mm(
                            (bounds.min.x + bounds.max.x) * 0.5,
                            (bounds.min.y + bounds.max.y) * 0.5,
                        );
                        Some((split, f64::from(spacing_mm), seam_origin))
                    }
                }
            } else {
                None
            };
            let internal_replaced = narrow_split.is_some();

            // Sparse role: canonical `sparse_infill_density` and the resolved
            // sparse width. Combined thick areas scale flow by the summed
            // height ratio; uncombined remainders keep the layer height and
            // void areas are excluded.
            let sparse_width = resolve_role_width(
                ExtrusionRole::SparseInfill,
                first_layer,
                false,
                &region_width_context,
            );
            for (expoly, flow_factor) in sparse_emission_parts(region) {
                let emission_height = if flow_factor != 1.0 {
                    region.sparse_infill_height_mm().unwrap_or(layer_height)
                } else {
                    layer_height
                };
                let sparse_flow_spacing_mm =
                    line_width_to_spacing(sparse_width, emission_height).unwrap_or(sparse_width);
                emit_polys(
                    std::slice::from_ref(&expoly),
                    ExtrusionRole::SparseInfill,
                    ExtrusionRole::SparseInfill,
                    region_density / fill_multiline as f32,
                    sparse_flow_spacing_mm,
                    sparse_width,
                    flow_factor,
                    false,
                    region_angle_deg,
                    fill_multiline,
                    f64::from(sparse_flow_spacing_mm),
                    output,
                );
            }

            // Exposed/buried top shells: canonical fixes solid surfaces at
            // 100% (the two surface-density keys are packet 14's, not yet
            // declared here). The emitted role decides the width: depth 0 is
            // TopSolidInfill, deeper shells are InternalSolidInfill.
            let top_width =
                resolve_role_width(top_role.clone(), first_layer, false, &region_width_context);
            let top_flow_spacing =
                line_width_to_spacing(top_width, layer_height).unwrap_or(top_width);
            if !(internal_replaced && top_role == internal_role) {
                emit_polys(
                    region.top_solid_fill(),
                    top_role.clone(),
                    top_role,
                    SOLID_DENSITY,
                    top_flow_spacing,
                    top_width,
                    1.0,
                    true,
                    region_angle_deg,
                    1,
                    0.0,
                    output,
                );
            }

            let bottom_width = resolve_role_width(
                bottom_role.clone(),
                first_layer,
                false,
                &region_width_context,
            );
            let bottom_flow_spacing =
                line_width_to_spacing(bottom_width, layer_height).unwrap_or(bottom_width);
            if !(internal_replaced && bottom_role == internal_role) {
                emit_polys(
                    region.bottom_solid_fill(),
                    bottom_role.clone(),
                    bottom_role,
                    SOLID_DENSITY,
                    bottom_flow_spacing,
                    bottom_width,
                    1.0,
                    true,
                    region_angle_deg,
                    1,
                    0.0,
                    output,
                );
            }

            let internal_width = resolve_role_width(
                ExtrusionRole::InternalSolidInfill,
                first_layer,
                false,
                &region_width_context,
            );
            let internal_flow_spacing =
                line_width_to_spacing(internal_width, layer_height).unwrap_or(internal_width);
            if let Some((split, spacing_mm, seam_origin)) = narrow_split.as_ref() {
                // Packet 64 D3: all three sources share one role, so the normal
                // part is emitted once over the union-derived `normal`. Gyroid
                // emits raw waves, so it clips to the module-side
                // pattern-specific boundary packet 12's ADR-0025 amendment
                // permits (`raw_emitter_clip_domain`); wall-side boundaries
                // keep their pre-packet linker semantics.
                // Gyroid waves are generated over an expanded bbox of their
                // input polygon, so generating over the clip domain alone would
                // leave waves in the narrow part. The raw output is clipped to
                // the module-side boundary instead.
                let clip = raw_emitter_clip_domain(split, *spacing_mm);
                let mut normal_paths: Vec<ExtrusionPath3D> = Vec::new();
                for expoly in &split.normal {
                    let mut paths = self.fill_expolygon(
                        expoly,
                        z,
                        speed_factor,
                        SOLID_DENSITY,
                        internal_flow_spacing,
                        internal_width,
                        1.0,
                        region_angle_deg,
                        1,
                        0.0,
                    );
                    for path in &mut paths {
                        path.role = ExtrusionRole::InternalSolidInfill;
                    }
                    normal_paths.extend(paths);
                }
                for path in clip_paths_to_domain(normal_paths, &clip) {
                    let _ = output.push_solid_path(path);
                }
                let seam_gap = read_region_seam_gap(region, self.seam_gap)?;
                emit_concentric_narrow(
                    *seam_origin,
                    &split.narrow,
                    *spacing_mm,
                    f64::from(layer_height),
                    f64::from(region_width_context.nozzle_diameter),
                    seam_gap,
                    z,
                    &mut locks,
                    output,
                )?;
            } else {
                emit_polys(
                    region.internal_solid_fill(),
                    // The internal bucket's role: the internal-solid label at
                    // `internal_solid_infill_line_width`, gated on its own claim.
                    ExtrusionRole::InternalSolidInfill,
                    ExtrusionRole::InternalSolidInfill,
                    SOLID_DENSITY,
                    internal_flow_spacing,
                    internal_width,
                    1.0,
                    true,
                    region_angle_deg,
                    1,
                    0.0,
                    output,
                );
            }

            // Bridges: canonical `Layer::make_fills` overrides every bridge
            // surface to 100 then applies `bridge_density` (external) or
            // `internal_bridge_density` (internal). `bridge_areas` carries
            // both groups; `internal_bridge_areas` identifies the internal
            // subset, exactly as rectilinear-infill splits them.
            let internal_bridge_areas = region.internal_bridge_areas();
            let external_bridge = if internal_bridge_areas.is_empty() {
                region.bridge_areas().to_vec()
            } else {
                slicer_sdk::host::clip_polygons(
                    region.bridge_areas(),
                    internal_bridge_areas,
                    slicer_sdk::host::ClipOperation::Difference,
                )
            };
            let bridge_width = resolve_role_width(
                ExtrusionRole::BridgeInfill,
                first_layer,
                true,
                &region_width_context,
            );
            let bridge_roles = [
                (false, external_bridge),
                (true, internal_bridge_areas.to_vec()),
            ];
            for (is_internal_bridge, bridge_polys) in bridge_roles {
                let (density, flow_ratio, thick_bridge) = if is_internal_bridge {
                    (
                        slicer_sdk::config_resolution::resolve_percent_float(
                            region,
                            "internal_bridge_density",
                            self.internal_bridge_density,
                        ),
                        region
                            .config()
                            .and_then(|config| config.get_float("internal_bridge_flow"))
                            .map(|value| value as f32)
                            .unwrap_or(self.internal_bridge_flow_ratio),
                        region
                            .config()
                            .and_then(|config| config.get_bool("thick_internal_bridges"))
                            .unwrap_or(self.thick_internal_bridges),
                    )
                } else {
                    (
                        slicer_sdk::config_resolution::resolve_percent_float(
                            region,
                            "bridge_density",
                            self.bridge_density,
                        ),
                        region
                            .config()
                            .and_then(|config| config.get_float("bridge_flow"))
                            .map(|value| value as f32)
                            .unwrap_or(self.bridge_flow_ratio),
                        region
                            .config()
                            .and_then(|config| config.get_bool("thick_bridges"))
                            .unwrap_or(self.thick_bridges),
                    )
                };

                // Canonical `LayerRegion::bridging_flow` (through
                // `Fill::params.spacing`): thick bridges use the round-thread
                // diameter and its spacing; flat bridges use the resolved
                // width and `line_width_to_spacing`. Shape B's shared owner
                // derives the flow's thread base and emitted bead; the local
                // `bridge_width` binding remains necessary for spacing/emission.
                let spacing_base_mm = if thick_bridge {
                    canonical_bridging_flow(
                        region_width_context.bridge_line_width,
                        flow_ratio,
                        region_width_context.nozzle_diameter,
                    )
                    .spacing_mm
                } else {
                    line_width_to_spacing(bridge_width, layer_height).unwrap_or(bridge_width)
                };
                let flow_factor = bridge_flow_factor(
                    &region_width_context,
                    &BridgeFlowRequest {
                        flow_ratio,
                        thick_bridges: thick_bridge,
                        first_layer,
                        layer_height_mm: layer_height,
                    },
                );
                let role = if is_internal_bridge {
                    ExtrusionRole::InternalBridgeInfill
                } else {
                    ExtrusionRole::BridgeInfill
                };
                emit_polys(
                    &bridge_polys,
                    role,
                    ExtrusionRole::BridgeInfill,
                    density,
                    spacing_base_mm,
                    bridge_width,
                    flow_factor,
                    true,
                    self.base_angle as f64,
                    1,
                    0.0,
                    output,
                );
            }
        }

        Ok(())
    }
}

impl GyroidInfill {
    /// Generate gyroid wave fill for a single ExPolygon.
    ///
    /// `density`, `spacing_base_mm`, `width_mm` and `flow_factor` are passed
    /// in by the caller rather than read from `self`, so each emitted role can
    /// carry its own canonical values (wayfinder ticket 127): the sparse role's
    /// per-region density/width override (packet 131 / TASK-256), the solid
    /// roles' full density, and the bridge roles' density/flow family.
    #[allow(clippy::too_many_arguments)]
    fn fill_expolygon(
        &self,
        expoly: &ExPolygon,
        z: f32,
        speed_factor: f32,
        density: f32,
        spacing_base_mm: f32,
        width_mm: f32,
        flow_factor: f32,
        base_angle_deg: f64,
        multiline: u32,
        multiline_spacing_mm: f64,
    ) -> Vec<ExtrusionPath3D> {
        // Compute density-adjusted spacing in mm. `spacing_base_mm` is
        // canonical `Fill::params.spacing` (always a flow spacing: the
        // rounded-cross-section flow spacing for sparse/solid, the bridging
        // flow spacing for bridges); `DensityAdjust` divides it exactly as
        // `FillGyroid::_fill_surface_single` does.
        let density_adjusted = (density as f64) * DENSITY_ADJUST;
        if density_adjusted <= 0.0 {
            return Vec::new();
        }
        let spacing_mm = spacing_base_mm as f64 / density_adjusted;

        // Compute world-space bbox center (BEFORE rotation) — used as rotation pivot
        let (bb_w_min_x, bb_w_min_y, bb_w_max_x, bb_w_max_y) = {
            let mut min_x = f64::MAX;
            let mut min_y = f64::MAX;
            let mut max_x = f64::MIN;
            let mut max_y = f64::MIN;
            for pt in &expoly.contour.points {
                let x = slicer_ir::units_to_mm(pt.x) as f64;
                let y = slicer_ir::units_to_mm(pt.y) as f64;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            (min_x, min_y, max_x, max_y)
        };
        let bb_w_width = bb_w_max_x - bb_w_min_x;
        let bb_w_height = bb_w_max_y - bb_w_min_y;

        if bb_w_width <= 0.0 || bb_w_height <= 0.0 {
            return Vec::new();
        }

        let cx = (bb_w_min_x + bb_w_max_x) / 2.0;
        let cy = (bb_w_min_y + bb_w_max_y) / 2.0;

        // Compute rotation angle (base + correction)
        let infill_direction_rad = (base_angle_deg + CORRECTION_ANGLE_DEG).to_radians();

        // Scale factor: converts from normalized gyroid units to mm
        let scale_factor = spacing_mm;
        if scale_factor <= 0.0 {
            return Vec::new();
        }

        // Normalized Z in gyroid units
        let z_norm = (z as f64) / scale_factor;
        let z_sin = z_norm.sin();
        let z_cos = z_norm.cos();

        // Choose orientation based on z phase
        let vertical = z_sin.abs() <= z_cos.abs();

        // Rotate the polygon by -angle around the world bbox center so we work
        // in the rotated frame. Using the bbox center as the pivot (not the
        // origin) ensures the back-rotation around the same center is an exact
        // inverse for off-center polygons.
        let rotated_expoly = rotate_expolygon(expoly, -infill_direction_rad, cx, cy);

        // Compute bbox of the rotated polygon in mm
        let (bb_min_x, bb_min_y, bb_max_x, bb_max_y) = {
            let mut min_x = f64::MAX;
            let mut min_y = f64::MAX;
            let mut max_x = f64::MIN;
            let mut max_y = f64::MIN;
            for pt in &rotated_expoly.contour.points {
                let x = slicer_ir::units_to_mm(pt.x) as f64;
                let y = slicer_ir::units_to_mm(pt.y) as f64;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            (min_x, min_y, max_x, max_y)
        };
        let mut bb_width = bb_max_x - bb_min_x;
        let mut bb_height = bb_max_y - bb_min_y;

        // Align bbox minima to grid for phase-coherent waves across layers
        let grid = 2.0 * PI * scale_factor;
        let bb_min_x = align_to_grid(bb_min_x, grid);
        let bb_min_y = align_to_grid(bb_min_y, grid);

        // Expand bounding box by a few spacings to prevent edge artifacts
        let expand = 10.0 * spacing_mm;
        let bb_min_x = bb_min_x - expand;
        let bb_min_y = bb_min_y - expand;
        bb_width += 2.0 * expand;
        bb_height += 2.0 * expand;

        // Convert bbox dimensions to gyroid units
        let mut width = bb_width / scale_factor;
        let mut height = bb_height / scale_factor;

        // Set up orientation-dependent bounds
        let (lower_bound, upper_bound, flip_init);
        if vertical {
            flip_init = false;
            lower_bound = -PI;
            upper_bound = width - FRAC_PI_2;
            std::mem::swap(&mut width, &mut height);
        } else {
            flip_init = true;
            lower_bound = 0.0;
            upper_bound = height;
        }

        // Adaptive sample tolerance
        let tolerance = (spacing_mm / 2.0).min(PATTERN_TOLERANCE) / scale_factor;
        let tolerance = tolerance.max(0.01); // prevent infinite refinement

        // Build two period templates: odd and even (phase-shifted)
        let one_period_odd = make_one_period(width, z_cos, z_sin, vertical, flip_init, tolerance);
        let one_period_even = make_one_period(width, z_cos, z_sin, vertical, !flip_init, tolerance);

        // Generate wave polylines
        let mut wave_points_set: Vec<Vec<(f64, f64)>> = Vec::new();

        let mut y0 = lower_bound;
        while y0 < upper_bound + 1e-9 {
            // Odd wave
            let pts = make_wave(
                &one_period_odd,
                width,
                height,
                y0,
                z_cos,
                z_sin,
                vertical,
                flip_init,
            );
            if !pts.is_empty() {
                wave_points_set.push(pts);
            }

            // Even wave (offset by PI)
            y0 += PI;
            if y0 < upper_bound + 1e-9 {
                let pts = make_wave(
                    &one_period_even,
                    width,
                    height,
                    y0,
                    z_cos,
                    z_sin,
                    vertical,
                    !flip_init,
                );
                if !pts.is_empty() {
                    wave_points_set.push(pts);
                }
            }

            y0 += PI;
        }

        // Convert wave polylines from gyroid units to mm in the rotated frame,
        // then rotate back to world space around the world bbox center.
        let cos_a = infill_direction_rad.cos();
        let sin_a = infill_direction_rad.sin();

        let world_waves: Vec<Vec<(f64, f64)>> = wave_points_set
            .iter()
            .map(|wave_pts| {
                wave_pts
                    .iter()
                    .map(|&(gx, gy)| {
                        let mx_rot = gx * scale_factor + bb_min_x;
                        let my_rot = gy * scale_factor + bb_min_y;
                        let dx = mx_rot - cx;
                        let dy = my_rot - cy;
                        let wx = dx * cos_a - dy * sin_a + cx;
                        let wy = dx * sin_a + dy * cos_a + cy;
                        (wx, wy)
                    })
                    .collect()
            })
            .collect();

        // Canonical `FillGyroid::_fill_surface_single` applies `multiline_fill`
        // to the whole wave set before clipping; N = 1 keeps the exact f32
        // wave coordinates untouched.
        let wave_point_sets: Vec<Vec<(f64, f64)>> = if multiline > 1 {
            let mut polylines: Vec<Vec<Point2>> = world_waves
                .iter()
                .map(|wave| {
                    wave.iter()
                        .map(|&(x, y)| Point2 {
                            x: slicer_ir::mm_to_units(x as f32),
                            y: slicer_ir::mm_to_units(y as f32),
                        })
                        .collect()
                })
                .collect();
            slicer_core::fill_lines::multiline_fill(
                &mut polylines,
                multiline,
                multiline_spacing_mm,
            );
            polylines
                .into_iter()
                .map(|polyline| {
                    polyline
                        .into_iter()
                        .map(|p| {
                            let (x, y) = p.to_mm();
                            (f64::from(x), f64::from(y))
                        })
                        .collect()
                })
                .collect()
        } else {
            world_waves
        };

        let mut result = Vec::new();
        for mm_points in &wave_point_sets {
            // Emit raw — no clipping (ADR-0025 degraded-not-failed)
            if mm_points.len() < 2 {
                continue;
            }

            let points: Vec<Point3WithWidth> = mm_points
                .iter()
                .map(|&(x, y)| Point3WithWidth {
                    x: x as f32,
                    y: y as f32,
                    z,
                    width: width_mm,
                    flow_factor,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                })
                .collect();

            result.push(ExtrusionPath3D {
                points,
                role: ExtrusionRole::SparseInfill,
                speed_factor,
                tool_index: None,
                order_lock: None,
            });
        }

        result
    }
}

/// Evaluate the Gyroid curve y = f(x) at fixed z.
///
/// Inverts the implicit Gyroid surface equation
/// sin(x)cos(y) + sin(y)cos(z) + sin(z)cos(x) = 0
/// to solve for y given x and z.
///
/// Adapted from OrcaSlicer FillGyroid.cpp `f()`.
fn gyroid_f(x: f64, z_sin: f64, z_cos: f64, vertical: bool, flip: bool) -> f64 {
    if vertical {
        let phase_offset = if z_cos < 0.0 { PI } else { 0.0 } + PI;
        let a = (x + phase_offset).sin();
        let b = -z_cos;
        let res = z_sin * (x + phase_offset + if flip { PI } else { 0.0 }).cos();
        let r = (a * a + b * b).sqrt();
        if r < 1e-15 {
            return PI;
        }
        // Clamp to prevent NaN from asin
        let v1 = (a / r).clamp(-1.0, 1.0);
        let v2 = (res / r).clamp(-1.0, 1.0);
        v1.asin() + v2.asin() + PI
    } else {
        let phase_offset = if z_sin < 0.0 { PI } else { 0.0 };
        let a = (x + phase_offset).cos();
        let b = -z_sin;
        let res = z_cos * (x + phase_offset + if flip { 0.0 } else { PI }).sin();
        let r = (a * a + b * b).sqrt();
        if r < 1e-15 {
            return FRAC_PI_2;
        }
        // Clamp to prevent NaN from asin
        let v1 = (a / r).clamp(-1.0, 1.0);
        let v2 = (res / r).clamp(-1.0, 1.0);
        v1.asin() + v2.asin() + FRAC_PI_2
    }
}

/// Adaptively sample one period of the Gyroid curve.
///
/// Seeds with coarse samples at PI/2 intervals, then refines by inserting
/// midpoints wherever the cross-product area exceeds tolerance^2.
///
/// Adapted from OrcaSlicer FillGyroid.cpp `make_one_period()`.
fn make_one_period(
    width: f64,
    z_cos: f64,
    z_sin: f64,
    vertical: bool,
    flip: bool,
    tolerance: f64,
) -> Vec<(f64, f64)> {
    let limit = (2.0 * PI).min(width);
    let dx = FRAC_PI_2;

    let mut points: Vec<(f64, f64)> = Vec::new();

    // Seed with coarse samples
    let mut x = 0.0;
    while x < limit - 1e-9 {
        points.push((x, gyroid_f(x, z_sin, z_cos, vertical, flip)));
        x += dx;
    }
    points.push((limit, gyroid_f(limit, z_sin, z_cos, vertical, flip)));

    // Adaptive refinement
    let tol_sq = tolerance * tolerance;
    loop {
        let size = points.len();
        let mut new_pts: Vec<(f64, f64)> = Vec::new();

        for i in 1..size {
            let (lx, ly) = points[i - 1];
            let (rx, ry) = points[i];
            let mx = lx + (rx - lx) / 2.0;
            let my = gyroid_f(mx, z_sin, z_cos, vertical, flip);

            // Cross-product area test
            let ipx = mx - lx;
            let ipy = my - ly;
            let irx = mx - rx;
            let iry = my - ry;
            let cross = (ipx * iry - ipy * irx).abs();

            if cross > tol_sq {
                new_pts.push((mx, my));
            }
        }

        if new_pts.is_empty() {
            break;
        }

        points.extend(new_pts);
        points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    }

    points
}

/// Replicate one period template across the full width, apply offset, clamp,
/// and handle vertical axis swap.
///
/// Adapted from OrcaSlicer FillGyroid.cpp `make_wave()`.
#[allow(clippy::too_many_arguments)]
fn make_wave(
    one_period: &[(f64, f64)],
    width: f64,
    height: f64,
    offset: f64,
    z_cos: f64,
    z_sin: f64,
    vertical: bool,
    flip: bool,
) -> Vec<(f64, f64)> {
    if one_period.is_empty() {
        return Vec::new();
    }

    let mut points = one_period.to_vec();
    let period = points.last().unwrap().0;

    if period <= 0.0 {
        return Vec::new();
    }

    if width > period + 1e-9 {
        // Remove last point before tiling (it will be replaced by shifted copies)
        points.pop();
        let n = points.len();
        if n == 0 {
            return Vec::new();
        }

        let mut idx = 0;
        loop {
            let src = points[idx % n];
            let new_x = src.0 + ((idx / n) as f64 + 1.0) * period;
            if new_x >= width - 1e-9 {
                break;
            }
            points.push((new_x, src.1));
            idx += 1;
        }

        // Add final point at exactly width
        points.push((width, gyroid_f(width, z_sin, z_cos, vertical, flip)));
    }

    // Apply offset, clamp, and axis swap
    let mut result: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for (px, py) in points {
        let mut y = py + offset;
        y = y.clamp(0.0, height);
        if vertical {
            result.push((y, px));
        } else {
            result.push((px, y));
        }
    }

    result
}

/// Snap a value down to the nearest multiple of `grid`.
///
/// Mirrors OrcaSlicer's `align_to_grid` (FillGyroid.cpp): `std::floor(val/grid)*grid`.
/// Rust's `%` is a truncated remainder (toward zero), so `val - val%grid` would round
/// negative values toward zero instead of down. Use `(val/grid).floor() * grid` for the
/// correct `floor` semantics.
pub fn align_to_grid(val: f64, grid: f64) -> f64 {
    (val / grid).floor() * grid
}

/// Rotate an ExPolygon around the pivot `(pivot_x, pivot_y)` by `angle_rad`.
///
/// The pivot is the world bbox center of the input polygon; using the same
/// pivot at the back-rotation step makes the rotation an exact inverse.
fn rotate_expolygon(expoly: &ExPolygon, angle_rad: f64, pivot_x: f64, pivot_y: f64) -> ExPolygon {
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();
    let rotate_pt = |pt: Point2| -> Point2 {
        let x = slicer_ir::units_to_mm(pt.x) as f64;
        let y = slicer_ir::units_to_mm(pt.y) as f64;
        let dx = x - pivot_x;
        let dy = y - pivot_y;
        let rx = dx * cos_a - dy * sin_a + pivot_x;
        let ry = dx * sin_a + dy * cos_a + pivot_y;
        Point2::from_mm(rx as f32, ry as f32)
    };
    let contour = Polygon {
        points: expoly
            .contour
            .points
            .iter()
            .map(|p| rotate_pt(*p))
            .collect(),
    };
    let holes = expoly
        .holes
        .iter()
        .map(|h| Polygon {
            points: h.points.iter().map(|p| rotate_pt(*p)).collect(),
        })
        .collect();
    ExPolygon { contour, holes }
}

// Out-of-line property module. The two separate gates are load-bearing: the
// default build never compiles it, and the feature alone (without a test
// build) cannot pull Proptest or the property engine into a normal graph.
// `cargo xtask check-literals` does not follow this declaration — see the
// file's own literal-review note.
#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_config_defaults() {
        // Packet 06 (AC-3): `bridge_line_width` / `initial_layer_line_width`
        // are contract-required reads (`require_abs_value`); a bound view
        // always holds them at their manifest defaults (0.0, the auto
        // sentinel that the host seeds for `float_or_percent`). Seed them so
        // the empty-view default probe behaves like a bound view.
        let mut values = std::collections::HashMap::<String, ConfigValue>::new();
        values.insert("bridge_line_width".into(), ConfigValue::Float(0.0));
        values.insert("initial_layer_line_width".into(), ConfigValue::Float(0.0));
        // Packet 04 (TASK-565): the host expands the line_width auto-0
        // sentinel (1.125 × nozzle_diameter) before guests see the view, so
        // a bound view already holds the expanded width (0.45 at the
        // default 0.4 mm nozzle). Seed the bound value; the
        // production auto-expansion lives host-side now.
        values.insert("line_width".into(), ConfigValue::Float(0.45));
        values.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
        // Declared keys (gyroid-infill.toml) seeded at their manifest
        // defaults, mirroring the production `seed_registry_defaults` step.
        // `sparse_infill_density` is the canonical percent key (20 = 20%).
        values.insert("sparse_infill_density".into(), ConfigValue::Float(20.0));
        values.insert("infill_direction".into(), ConfigValue::Float(45.0));
        values.insert("fill_multiline".into(), ConfigValue::Int(1));
        // Packet 64 manifest defaults (required reads).
        values.insert(
            "detect_narrow_internal_solid_infill".into(),
            ConfigValue::Bool(true),
        );
        values.insert("seam_gap".into(), ConfigValue::Float(0.04));
        // Wayfinder ticket 127: the bridge density/flow family at manifest
        // defaults (100% / 1.0 / false / true).
        values.insert("bridge_density".into(), ConfigValue::Percent(100.0));
        values.insert("bridge_flow".into(), ConfigValue::Float(1.0));
        values.insert("thick_bridges".into(), ConfigValue::Bool(false));
        values.insert(
            "internal_bridge_density".into(),
            ConfigValue::Percent(100.0),
        );
        values.insert("internal_bridge_flow".into(), ConfigValue::Float(1.0));
        values.insert("thick_internal_bridges".into(), ConfigValue::Bool(true));
        let config = ConfigView::from_map(values);
        let module = GyroidInfill::from_config(&config).unwrap();
        assert!((module.density - 0.2).abs() < 0.001);
        // Packet 185 (AC-5): a bound view's line_width resolves to the
        // canonical auto width 1.125 × nozzle_diameter (0.45 at the
        // default 0.4 mm nozzle), not the legacy 0.4 mm default.
        assert!((module.line_width - 0.45).abs() < 0.001);
    }

    #[test]
    fn gyroid_f_no_nan() {
        // Test the gyroid function at various z values to ensure no NaN
        for z in [
            0.0_f64,
            0.5,
            1.0,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
            std::f64::consts::TAU,
            100.0,
        ] {
            let z_sin = z.sin();
            let z_cos = z.cos();
            for x in [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0] {
                let y_h = gyroid_f(x, z_sin, z_cos, false, false);
                let y_v = gyroid_f(x, z_sin, z_cos, true, false);
                assert!(!y_h.is_nan(), "NaN at x={}, z={} (horizontal)", x, z);
                assert!(!y_v.is_nan(), "NaN at x={}, z={} (vertical)", x, z);
            }
        }
    }

    #[test]
    fn make_one_period_produces_points() {
        let z = 1.0_f64;
        let pts = make_one_period(10.0, z.cos(), z.sin(), false, true, 0.2);
        assert!(pts.len() >= 5, "should produce at least seed points");
        // Should be sorted by x
        for i in 1..pts.len() {
            assert!(pts[i].0 >= pts[i - 1].0, "points should be x-sorted");
        }
    }

    fn bound_config() -> ConfigView {
        let mut values = std::collections::HashMap::<String, ConfigValue>::new();
        values.insert("bridge_line_width".into(), ConfigValue::Float(0.0));
        values.insert("initial_layer_line_width".into(), ConfigValue::Float(0.0));
        values.insert("line_width".into(), ConfigValue::Float(0.45));
        values.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
        values.insert("sparse_infill_density".into(), ConfigValue::Float(20.0));
        values.insert("infill_direction".into(), ConfigValue::Float(45.0));
        values.insert("fill_multiline".into(), ConfigValue::Int(1));
        values.insert("bridge_density".into(), ConfigValue::Percent(100.0));
        values.insert("bridge_flow".into(), ConfigValue::Float(1.0));
        values.insert("thick_bridges".into(), ConfigValue::Bool(false));
        values.insert(
            "internal_bridge_density".into(),
            ConfigValue::Percent(100.0),
        );
        values.insert("internal_bridge_flow".into(), ConfigValue::Float(1.0));
        values.insert("thick_internal_bridges".into(), ConfigValue::Bool(true));
        values.insert(
            "detect_narrow_internal_solid_infill".into(),
            ConfigValue::Bool(false),
        );
        values.insert("seam_gap".into(), ConfigValue::Float(0.04));
        ConfigView::from_map(values)
    }

    fn rectangle(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x0, y0),
                    Point2::from_mm(x1, y0),
                    Point2::from_mm(x1, y1),
                    Point2::from_mm(x0, y1),
                ],
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn combined_height_scales_combined_sparse_and_excludes_void() {
        let config = bound_config();
        let module = GyroidInfill::from_config(&config).unwrap();
        let build_region = |combined: bool, void_all: bool| {
            let mut region = SliceRegionView::default();
            region.set_object_id("obj");
            region.set_region_id(1);
            region.set_z(0.3);
            region.set_effective_layer_height(0.2);
            region.set_held_claims(vec![
                "claim:sparse-fill".to_string(),
                "claim:top-fill".to_string(),
            ]);
            region.set_sparse_infill_area(vec![rectangle(0.0, 0.0, 10.0, 10.0)]);
            if void_all {
                region.set_sparse_infill_void_areas(vec![rectangle(0.0, 0.0, 10.0, 10.0)]);
            } else if combined {
                region.set_combined_sparse_infill_areas(vec![rectangle(0.0, 0.0, 5.0, 10.0)]);
                region.set_sparse_infill_void_areas(vec![rectangle(5.0, 0.0, 7.0, 10.0)]);
                region.set_sparse_infill_height_mm(Some(0.4));
            }
            region.set_top_solid_fill(vec![rectangle(0.0, 10.0, 10.0, 12.0)]);
            region
        };

        let mut output = InfillOutputBuilder::new();
        module
            .run_infill(
                1,
                &[build_region(true, false)],
                &PaintRegionLayerView::new(0),
                &mut output,
                &config,
            )
            .expect("gyroid combined run");
        let sparse = output.sparse_paths();
        let scaled = sparse
            .iter()
            .filter(|path| (path.points[0].flow_factor - 2.0).abs() < 1e-4)
            .count();
        let unscaled = sparse
            .iter()
            .filter(|path| (path.points[0].flow_factor - 1.0).abs() < 1e-4)
            .count();
        assert!(
            scaled > 0,
            "combined gyroid sparse area must emit scaled flow"
        );
        assert!(
            unscaled > 0,
            "uncombined gyroid remainder must keep layer height"
        );
        let solid = output.solid_paths();
        assert!(!solid.is_empty(), "top solid fill must emit");
        assert!(
            solid
                .iter()
                .flat_map(|path| &path.points)
                .all(|point| (point.flow_factor - 1.0).abs() < 1e-4),
            "solid wall roles keep the original per-layer height"
        );

        let mut void_output = InfillOutputBuilder::new();
        module
            .run_infill(
                1,
                &[build_region(false, true)],
                &PaintRegionLayerView::new(0),
                &mut void_output,
                &config,
            )
            .expect("gyroid void run");
        assert!(
            void_output.sparse_paths().is_empty(),
            "voided sparse area must emit no sparse paths"
        );
    }
}
