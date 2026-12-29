// -----------------------------------------------------------------------------
// Ported from OrcaSlicer (AGPLv3). This file is an LLM-generated Rust port
// of the rectilinear scan-line discipline in
// OrcaSlicerDocumented/src/libslic3r/Fill/FillRectilinear.cpp
// (fill_surface_by_lines / slice_region_by_vertical_lines) and
// FillBase.cpp (infill_direction, adjust_solid_spacing).
// -----------------------------------------------------------------------------
//
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillRectilinear.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Rectilinear sparse infill generator module.
//!
//! Implements `LayerModule::run_infill` for the `Layer::Infill` stage.
//! Generates parallel scan-line fill patterns at the configured angle.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_core::flow::{
    bridge_flow_factor, canonical_bridging_flow, line_width_to_spacing, resolve_role_width,
    BridgeFlowRequest, RoleWidthContext,
};
use slicer_core::polygon_ops::{difference, intersection};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point3WithWidth,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// Split a region's sparse bucket into emission parts with their flow factor:
/// combined thick areas scale extrusion volume by `sparse_infill_height_mm /
/// effective_layer_height`, the uncombined remainder stays at 1.0, and
/// `sparse_infill_void_areas` are excluded from sparse emission.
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

/// Solid shell polygons are emitted at full density, independently of sparse
/// infill density.
const SOLID_DENSITY: f32 = 1.0;

/// Module-local fatal error code: `object_bounds` returned `HostUnavailable`.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;

/// Rectilinear infill generator.
///
/// Produces parallel fill lines via scan-line polygon intersection,
/// alternating direction by 90 degrees on each layer.
pub struct RectilinearInfill {
    /// Infill density (0.0 to 1.0).
    density: f32,
    /// Base infill angle in degrees.
    base_angle: f32,
    /// Extrusion line width in millimeters.
    line_width: f32,
    /// Global role-specific width inputs used for solid paths.
    width_context: RoleWidthContext,
    /// Bridge line density, expressed as a fraction of full density.
    bridge_density: f32,
    /// Bridge extrusion speed in millimeters per second.
    bridge_speed: f32,
    /// Bridge flow ratio.
    bridge_flow_ratio: f32,
    /// Whether bridge paths use the round-thread flow model.
    thick_bridges: bool,
    /// Internal bridge density, expressed as a fraction of full density.
    internal_bridge_density: f32,
    /// Internal bridge extrusion speed in millimeters per second.
    internal_bridge_speed: f32,
    /// Internal bridge flow ratio.
    internal_bridge_flow_ratio: f32,
    /// Whether internal bridge paths use the round-thread flow model.
    thick_internal_bridges: bool,
    /// Role-specific speeds retained for module configuration compatibility.
    top_surface_speed: f32,
    internal_solid_infill_speed: f32,
    sparse_infill_speed: f32,
    /// Owned internal-bridge controls. The angle and extra-layer controls are
    /// parsed here; the post-process seam currently consumes neither channel.
    dont_filter_internal_bridges: bool,
    enable_extra_bridge_layer: bool,
    internal_bridge_angle: f32,
    /// Sparse multiline count (`fill_multiline`, canonical `FillParams.multiline`).
    fill_multiline: i64,
    /// Canonical `align_infill_direction_to_model` (host key, default false).
    align_infill_direction_to_model: bool,
    /// Host-published per-object model rotation in degrees.
    model_rotation_deg: f32,
}

#[slicer_module]
impl LayerModule for RectilinearInfill {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Canonical `sparse_infill_density` is coPercent (default 20 = 20%):
        // resolve against base 100 and divide by 100 for the fraction. The
        // registry seeds every declared key's default into a bound view, so an
        // absent key is a contract violation, not a configurable fallback
        // (packet 06 fail-closed semantics; mirrors arachne-perimeters).
        let density = config.require_abs_value("sparse_infill_density", 100.0)? as f32 / 100.0;

        // Canonical `infill_direction` (Orca `coFloat`, default 45).
        let base_angle = config.require_float("infill_direction")? as f32;

        // Packet 05 (MX-023): the declared per-extruder nozzle is the single
        // from-config base for the width context and both absolute-width reads.
        let nozzle_diameter = config.require_float("nozzle_diameter")?;

        // `top_surface_speed`, `internal_solid_infill_speed`,
        // `sparse_infill_speed`, and `internal_bridge_angle` are declared
        // `float` with literal defaults in the manifest: required reads.
        let required_speed =
            |key: &str| -> Result<f32, ModuleError> { Ok(config.require_float(key)? as f32) };

        // The three role line-width keys below are typed `float_or_percent`
        // with `base_key = "nozzle_diameter"`; their `0.0` arms are the
        // canonical auto sentinel consumed by `resolve_role_width` (zero role
        // width falls through to the base width), NOT dead literal defaults,
        // so they stay on the raw `get` read (matches `line_width` above and
        // the sentinel exception in the packet-06 migration rules).
        let width_value = |key: &str| match config.get(key) {
            Some(ConfigValue::Float(w)) => *w as f32,
            Some(ConfigValue::Int(w)) => *w as f32,
            _ => 0.0,
        };
        let width_context = RoleWidthContext {
            // Packet 185 (AC-5): absent `line_width` is the canonical auto-0
            // sentinel (resolved to 1.125 × nozzle by `resolve_role_width`),
            // not the legacy 0.4 mm default. This per-invocation read keeps its
            // documented sentinel arm: the 0.0 value is semantic (auto), not a
            // dead literal default.
            line_width: match config.get("line_width") {
                Some(ConfigValue::Float(w)) => *w as f32,
                Some(ConfigValue::Int(w)) => *w as f32,
                _ => 0.0,
            },
            nozzle_diameter: nozzle_diameter as f32,
            // Both keys are typed `float_or_percent` with
            // `base_key = "nozzle_diameter"` in the manifest: read with
            // `require_abs_value` against the declared nozzle base, NOT
            // `require_float` (packet 06 locked assumption, mirrors
            // arachne-perimeters).
            bridge_line_width: config.require_abs_value("bridge_line_width", nozzle_diameter)?
                as f32,
            initial_layer_line_width: config
                .require_abs_value("initial_layer_line_width", nozzle_diameter)?
                as f32,
            top_surface_line_width: width_value("top_surface_line_width"),
            internal_solid_infill_line_width: width_value("internal_solid_infill_line_width"),
            sparse_infill_line_width: width_value("sparse_infill_line_width"),
            ..RoleWidthContext::default()
        };
        let line_width =
            resolve_role_width(ExtrusionRole::SparseInfill, false, false, &width_context);

        // `bridge_density` and `internal_bridge_density` are typed
        // `float_or_percent` in the manifest (declared without a base_key):
        // read with `require_abs_value` against the identity base 1.0, NOT
        // `require_float` (packet 06, mirrors arachne-perimeters).
        let bridge_density = config.require_abs_value("bridge_density", 1.0)? as f32;
        let bridge_speed = config.require_float("bridge_speed")? as f32;
        let bridge_flow_ratio = config.require_float("bridge_flow")? as f32;
        let thick_bridges = config.require_bool("thick_bridges")?;

        let internal_bridge_density =
            config.require_abs_value("internal_bridge_density", 1.0)? as f32;
        let internal_bridge_speed = config
            .get_abs_value("internal_bridge_speed", f64::from(bridge_speed))
            .map(|speed| speed as f32)
            .unwrap_or(bridge_speed * 1.5);
        let internal_bridge_flow_ratio = config.require_float("internal_bridge_flow")? as f32;
        let thick_internal_bridges = config.require_bool("thick_internal_bridges")?;

        let top_surface_speed = required_speed("top_surface_speed")?;
        let internal_solid_infill_speed = required_speed("internal_solid_infill_speed")?;
        let sparse_infill_speed = required_speed("sparse_infill_speed")?;
        let dont_filter_internal_bridges = config.require_bool("dont_filter_internal_bridges")?;
        let enable_extra_bridge_layer = config.require_bool("enable_extra_bridge_layer")?;
        let internal_bridge_angle = required_speed("internal_bridge_angle")?;

        Ok(Self {
            density,
            base_angle,
            line_width,
            width_context,
            bridge_density,
            bridge_speed,
            bridge_flow_ratio,
            thick_bridges,
            internal_bridge_density,
            internal_bridge_speed,
            internal_bridge_flow_ratio,
            thick_internal_bridges,
            top_surface_speed,
            internal_solid_infill_speed,
            sparse_infill_speed,
            dont_filter_internal_bridges,
            enable_extra_bridge_layer,
            internal_bridge_angle,
            fill_multiline: config.require_int("fill_multiline")?,
            align_infill_direction_to_model: config
                .get_bool("align_infill_direction_to_model")
                .unwrap_or(false),
            model_rotation_deg: config
                .get_float("model_rotation_deg")
                .map(|value| value as f32)
                .unwrap_or(0.0),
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
        // Rectilinear direction is constant across layers; only the optional
        // scan-line shift alternates. The per-region angle is composed inside
        // the region loop (alignment adds the model rotation).

        // Feedrate is resolved by the host from each emitted role, so these
        // speed fields are not read here: `crates/slicer-ir/src/feedrate.rs`'s
        // `FeedrateConfig::from_raw_config` builds the host's feedrate table
        // from the raw config (`SPEED_KEYS`, which includes
        // `top_surface_speed`, `sparse_infill_speed` and — since wayfinder
        // ticket 133 — `internal_solid_infill_speed`, whose key
        // `crates/slicer-gcode/src/emit.rs` resolves for the
        // `InternalSolidInfill` role), and the emitter consults that table.
        // Do not couple sparse, solid, and bridge paths through one scalar.
        let speed_factor = 1.0;
        // The bridge settings are intentionally owned by the host: its
        // `PrePass::ShellClassification` internal-bridge gate reads the same
        // resolved keys and applies the filter, the angle override, and the
        // extra bridge layer while authoring `internal_bridge_areas` and their
        // per-polygon angles. This module only emits what the host authored.
        //
        // The three speed fields are resolved here only so the tuple below
        // documents that ownership; they are otherwise unused by this module.
        let _host_bridge_settings = (
            self.top_surface_speed,
            self.internal_solid_infill_speed,
            self.sparse_infill_speed,
            self.dont_filter_internal_bridges,
            self.enable_extra_bridge_layer,
            self.internal_bridge_angle,
        );

        // Per-role per-polygon emit (Q3 + Q5 partition contract): the host
        // pre-partitions every region's wall-inset into five pairwise-disjoint
        // canonical fill polygons (`sparse_infill_area`, `top_solid_fill`,
        // `bottom_solid_fill`, `internal_solid_fill`, `bridge_areas`) with
        // precedence bridge > bottom > top > internal > sparse. Each role
        // emits over its own polygon — zero polygon math, zero per-region
        // role-pick. Per-region `sparse_infill_density` / `line_width`
        // overrides (packet 131 / TASK-256) are read through
        // `slicer_sdk::config_resolution` and forwarded to each
        // `scan_expolygon` call below.
        // See `crates/slicer-runtime/src/region_partition.rs`.
        for region in regions {
            output.begin_region(
                region.object_id(),
                *region.region_id(),
                region.variant_chain(),
            );
            let z = region.z();
            let region_fill_multiline = slicer_sdk::config_resolution::resolve_int(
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
            let angle_rad = region_angle_deg.to_radians();
            let std_cos_a = angle_rad.cos();
            let std_sin_a = angle_rad.sin();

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
            let region_line_width =
                slicer_sdk::config_resolution::resolve_float(region, "line_width", self.line_width);

            // A per-region base width override remains the fallback for role
            // widths whose dedicated setting is unset.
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
            // Packet 05 (MX-023): read the declared region nozzle directly;
            // generic SDK width resolvers are not substitutes for this read.
            region_width_context.nozzle_diameter = region
                .config()
                .and_then(|c| c.get_float("nozzle_diameter"))
                .map(|value| value as f32)
                .unwrap_or(self.width_context.nozzle_diameter);

            let sparse_spacing = if region_density > 0.0 {
                slicer_ir::mm_to_units(region_line_width / region_density)
            } else {
                0
            };

            // SparseInfill over the host-partitioned sparse-only polygon.
            let sparse_parts = sparse_emission_parts(region);
            if !sparse_parts.is_empty() && region.should_emit(ExtrusionRole::SparseInfill) {
                let combined_height = region.sparse_infill_height_mm();
                let multiline_branch = region_fill_multiline > 1 && !(region_density > 0.9999);
                if multiline_branch {
                    // Canonical `FillRectilinear::fill_surface` multiline branch:
                    // `params.full_infill()` is `density > 0.9999f`, so 0.9999
                    // itself still takes this branch.
                    let sparse_width = resolve_role_width(
                        ExtrusionRole::SparseInfill,
                        layer_index == 0,
                        false,
                        &region_width_context,
                    );
                    for (expoly, flow_factor) in &sparse_parts {
                        let layer_height = if *flow_factor != 1.0 {
                            combined_height.unwrap_or_else(|| region.effective_layer_height())
                        } else {
                            region.effective_layer_height()
                        };
                        if sparse_width > 0.0 {
                            let spacing_mm = line_width_to_spacing(sparse_width, layer_height)
                                .unwrap_or(sparse_width);
                            let spacing_units = slicer_ir::mm_to_units(spacing_mm);
                            if spacing_units > 0 {
                                let bounds = slicer_sdk::host::object_bounds(region.object_id())
                                    .map_err(|err| {
                                        ModuleError::fatal(
                                            ERR_OBJECT_BOUNDS_UNAVAILABLE,
                                            format!(
                                                "rectilinear-infill: object_bounds unavailable for {}: {err}",
                                                region.object_id()
                                            ),
                                        )
                                    })?;
                                let reference = slicer_ir::Point2 {
                                    x: slicer_ir::mm_to_units((bounds.min.x + bounds.max.x) / 2.0),
                                    y: slicer_ir::mm_to_units((bounds.min.y + bounds.max.y) / 2.0),
                                };
                                let sweep = [(0.0_f64, 0_i64)];
                                let lines = slicer_core::fill_lines::fill_surface_by_multilines(
                                    expoly,
                                    spacing_units,
                                    f64::from(region_density),
                                    region_fill_multiline,
                                    angle_rad,
                                    reference,
                                    &sweep,
                                );
                                for polyline in lines {
                                    if polyline.len() < 2 {
                                        continue;
                                    }
                                    let points: Vec<Point3WithWidth> = polyline
                                        .into_iter()
                                        .map(|p| {
                                            let (x, y) = p.to_mm();
                                            Point3WithWidth {
                                                x,
                                                y,
                                                z,
                                                width: sparse_width,
                                                flow_factor: *flow_factor,
                                                overhang_quartile: None,
                                                dist_to_top_mm: 0.0,
                                                overhang_distance_mm: None,
                                            }
                                        })
                                        .collect();
                                    let _ = output.push_sparse_path(ExtrusionPath3D {
                                        points,
                                        role: ExtrusionRole::SparseInfill,
                                        speed_factor: 1.0,
                                        tool_index: None,
                                        order_lock: None,
                                    });
                                }
                            }
                        }
                    }
                } else if sparse_spacing > 0 {
                    for (expoly, flow_factor) in &sparse_parts {
                        let paths = scan_expolygon(
                            expoly,
                            sparse_spacing,
                            std_cos_a,
                            std_sin_a,
                            z,
                            speed_factor,
                            *flow_factor,
                            &ExtrusionRole::SparseInfill,
                            region_line_width,
                            false,
                            0,
                        );
                        for path in paths {
                            let _ = output.push_sparse_path(path);
                        }
                    }
                }
            }

            // Top solid fill. Depth-0 (exposed) is the Top surface; deeper shell
            // layers (index ≥ 1) are Internal solid infill, gated on the role
            // actually emitted (the top claim vs the internal-solid claim).
            let top = region.top_solid_fill();
            let top_role = solid_fill_role(region.top_shell_index(), ExtrusionRole::TopSolidInfill);
            if !top.is_empty() && region.should_emit(top_role.clone()) {
                let role = top_role;
                let solid_line_width = resolve_role_width(
                    role.clone(),
                    layer_index == 0,
                    false,
                    &region_width_context,
                );
                let solid_spacing = slicer_ir::mm_to_units(solid_line_width / SOLID_DENSITY);
                for expoly in top {
                    let paths = scan_expolygon(
                        expoly,
                        solid_spacing,
                        std_cos_a,
                        std_sin_a,
                        z,
                        speed_factor,
                        1.0,
                        &role,
                        solid_line_width,
                        true,
                        0,
                    );
                    for path in paths {
                        let _ = output.push_solid_path(path);
                    }
                }
            }

            // Bottom solid fill. Depth-0 (exposed) is the Bottom surface; deeper
            // shell layers are Internal solid infill, gated on the role emitted.
            let bottom = region.bottom_solid_fill();
            let bottom_role = solid_fill_role(
                region.bottom_shell_index(),
                ExtrusionRole::BottomSolidInfill,
            );
            if !bottom.is_empty() && region.should_emit(bottom_role.clone()) {
                let role = bottom_role;
                let solid_line_width = resolve_role_width(
                    role.clone(),
                    layer_index == 0,
                    false,
                    &region_width_context,
                );
                let solid_spacing = slicer_ir::mm_to_units(solid_line_width / SOLID_DENSITY);
                for expoly in bottom {
                    let paths = scan_expolygon(
                        expoly,
                        solid_spacing,
                        std_cos_a,
                        std_sin_a,
                        z,
                        speed_factor,
                        1.0,
                        &role,
                        solid_line_width,
                        true,
                        0,
                    );
                    for path in paths {
                        let _ = output.push_solid_path(path);
                    }
                }
            }

            // Internal solid fill (the dedicated domain). Content by
            // construction: the PrePass shell-band marker carves to empty in
            // the fill-stage partition (it is a subset of `top_solid_fill`),
            // so what survives is the converted sparse islands
            // (`minimum_sparse_infill_area`). Emitted as
            // `ExtrusionRole::InternalSolidInfill` — canonical's per-surface
            // role, at the internal-solid width/speed — gated on the
            // internal-solid claim it emits.
            let internal = region.internal_solid_fill();
            if !internal.is_empty() && region.should_emit(ExtrusionRole::InternalSolidInfill) {
                let role = ExtrusionRole::InternalSolidInfill;
                let solid_line_width = resolve_role_width(
                    role.clone(),
                    layer_index == 0,
                    false,
                    &region_width_context,
                );
                let solid_spacing = slicer_ir::mm_to_units(solid_line_width / SOLID_DENSITY);
                for expoly in internal {
                    let paths = scan_expolygon(
                        expoly,
                        solid_spacing,
                        std_cos_a,
                        std_sin_a,
                        z,
                        speed_factor,
                        1.0,
                        &role,
                        solid_line_width,
                        true,
                        0,
                    );
                    for path in paths {
                        let _ = output.push_solid_path(path);
                    }
                }
            }

            // BridgeInfill over bridge_areas at the region's bridge orientation.
            //
            // `bridge_areas` also carries the qualified internal-bridge sites
            // the host's `gate_internal_bridge_sites` appended (they are
            // mirrored in `internal_bridge_areas`). Those are bridges over
            // sparse infill, not over air: canonical `bridge_over_infill`
            // classifies them `stInternalBridge`, printed at the internal
            // bridge speed/flow/density and labelled "Internal Bridge", each
            // surface at its own `bridge_angle`. So the external remainder
            // (`bridge_areas − internal_bridge_areas`) runs at the region's
            // `bridge_orientation_deg`, and every internal polygon `i` runs at
            // its host-authored `internal_bridge_angles_deg[i]` (falling back
            // to `bridge_orientation_deg` when the host sent no angles).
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
            // `external_bridge` is `bridge_areas − internal_bridge_areas`, so it
            // is never an internal bridge: the group is external by
            // construction. Internal membership is carried per polygon by
            // `internal_bridge_areas` below, not by a region-wide flag.
            let mut bridge_groups: Vec<(Vec<ExPolygon>, bool, f32)> =
                vec![(external_bridge, false, region.bridge_orientation_deg())];
            for (index, area) in internal_bridge_areas.iter().enumerate() {
                bridge_groups.push((
                    slicer_sdk::host::clip_polygons(
                        region.bridge_areas(),
                        std::slice::from_ref(area),
                        slicer_sdk::host::ClipOperation::Intersection,
                    ),
                    true,
                    region.internal_bridge_angle_deg(index),
                ));
            }
            for (bridge, is_internal_bridge, bridge_angle_deg) in bridge_groups {
                let bridge = bridge.as_slice();
                if bridge.is_empty() || !region.should_emit(ExtrusionRole::BridgeInfill) {
                    continue;
                }
                let bridge_role = if is_internal_bridge {
                    ExtrusionRole::InternalBridgeInfill
                } else {
                    ExtrusionRole::BridgeInfill
                };
                let rad = (bridge_angle_deg as f64).to_radians();
                let (bridge_cos_a, bridge_sin_a) = (rad.cos(), rad.sin());
                let bridge_width = resolve_role_width(
                    ExtrusionRole::BridgeInfill,
                    layer_index == 0,
                    true,
                    &region_width_context,
                );
                let layer_height = region.effective_layer_height();
                let bridge_flow_ratio = slicer_sdk::config_resolution::resolve_float(
                    region,
                    if is_internal_bridge {
                        "internal_bridge_flow"
                    } else {
                        "bridge_flow"
                    },
                    if is_internal_bridge {
                        self.internal_bridge_flow_ratio
                    } else {
                        self.bridge_flow_ratio
                    },
                );
                let thick_bridges = region
                    .config()
                    .and_then(|config| {
                        config.get_bool(if is_internal_bridge {
                            "thick_internal_bridges"
                        } else {
                            "thick_bridges"
                        })
                    })
                    .unwrap_or(if is_internal_bridge {
                        self.thick_internal_bridges
                    } else {
                        self.thick_bridges
                    });
                let bridge_spacing_mm = if thick_bridges {
                    canonical_bridging_flow(
                        region_width_context.bridge_line_width,
                        bridge_flow_ratio,
                        region_width_context.nozzle_diameter,
                    )
                    .spacing_mm
                } else {
                    line_width_to_spacing(bridge_width, layer_height).unwrap_or(bridge_width)
                };
                let bridge_density = slicer_sdk::config_resolution::resolve_float(
                    region,
                    if is_internal_bridge {
                        "internal_bridge_density"
                    } else {
                        "bridge_density"
                    },
                    if is_internal_bridge {
                        self.internal_bridge_density
                    } else {
                        self.bridge_density
                    },
                );
                let bridge_density = region
                    .config()
                    .and_then(|config| {
                        config.get_abs_value(
                            if is_internal_bridge {
                                "internal_bridge_density"
                            } else {
                                "bridge_density"
                            },
                            1.0,
                        )
                    })
                    .map(|density| density as f32)
                    .unwrap_or(bridge_density);
                let bridge_spacing = if bridge_density > 0.0 {
                    slicer_ir::mm_to_units(bridge_spacing_mm / bridge_density)
                } else {
                    0
                };
                let bridge_speed = if is_internal_bridge {
                    region
                        .config()
                        .and_then(|config| {
                            config.get_abs_value("internal_bridge_speed", self.bridge_speed as f64)
                        })
                        .map(|speed| speed as f32)
                        .unwrap_or(self.internal_bridge_speed)
                } else {
                    slicer_sdk::config_resolution::resolve_float(
                        region,
                        "bridge_speed",
                        self.bridge_speed,
                    )
                };
                // The G-code emitter resolves the role's base speed; this
                // scalar carries per-region speed overrides into that role.
                let configured_base_speed = if is_internal_bridge {
                    self.internal_bridge_speed
                } else {
                    self.bridge_speed
                };
                let bridge_speed_factor = if configured_base_speed > 0.0 {
                    bridge_speed / configured_base_speed
                } else {
                    1.0
                };
                let bridge_flow_factor = bridge_flow_factor(
                    &region_width_context,
                    &BridgeFlowRequest {
                        flow_ratio: bridge_flow_ratio,
                        thick_bridges,
                        first_layer: layer_index == 0,
                        layer_height_mm: layer_height,
                    },
                );
                for expoly in bridge {
                    let paths = scan_expolygon(
                        expoly,
                        bridge_spacing,
                        bridge_cos_a,
                        bridge_sin_a,
                        z,
                        bridge_speed_factor,
                        bridge_flow_factor,
                        &bridge_role,
                        bridge_width,
                        false,
                        0,
                    );
                    for path in paths {
                        let _ = output.push_solid_path(path);
                    }
                }
            }
        }

        Ok(())
    }
}

/// Maps a top/bottom shell depth index to the emitted extrusion role.
///
/// Depth 0 is the exposed surface (keeps `exposed` — Top/BottomSolidInfill);
/// any deeper shell layer (index ≥ 1) is `InternalSolidInfill`. A `None` index
/// (fill present without a recorded depth) is treated as the exposed surface to
/// preserve legacy behaviour.
fn solid_fill_role(shell_index: Option<u8>, exposed: ExtrusionRole) -> ExtrusionRole {
    match shell_index {
        Some(0) | None => exposed,
        Some(_) => ExtrusionRole::InternalSolidInfill,
    }
}

/// Canonical `Fill::_adjust_solid_spacing` spacing epsilon on this grid.
///
/// The source subtracts `EPSILON = 1e-4` from a `coord_t`, i.e. from a count of
/// coordinate-scaled units, not from a physical length
/// (`src/libslic3r/Fill/FillBase.cpp`). On the 100 nm grid any
/// `0 < epsilon < 1` unit produces the same truncated interval count: an exact
/// multiple `width = k * distance` drops to `k - 1` intervals, and every
/// nonzero remainder keeps `k`. Representing `width - EPSILON` as
/// `width - 1` is therefore exact for every integer `(width, distance)` pair.
const SOLID_SPACING_EPSILON_UNITS: i64 = 1;

/// Canonical 1.2x over-cap factor from `Fill::_adjust_solid_spacing`.
const SOLID_SPACING_FACTOR_MAX: f64 = 1.2;

/// Adjust solid infill line spacing so that the polygon width is divided
/// evenly, following canonical `Fill::_adjust_solid_spacing` (`FillBase.cpp`).
///
/// The interval count and interval distance use the canonical
/// `(width - EPSILON)` numerator and integer truncation; an over-cap factor is
/// rounded to `floor(distance * 1.2 + 0.5)` rather than reset to `distance`.
/// `distance` must be positive and `width` nonnegative: the caller guarantees
/// both, so this non-validating kernel keeps its empty/degenerate contract.
fn adjust_solid_spacing(width: i64, distance: i64) -> i64 {
    let adjusted_width = width.saturating_sub(SOLID_SPACING_EPSILON_UNITS);
    let number_of_intervals = adjusted_width / distance;
    if number_of_intervals < 1 {
        return distance;
    }
    let distance_new = adjusted_width / number_of_intervals;
    let factor = (distance_new as f64) / (distance as f64);
    if factor > SOLID_SPACING_FACTOR_MAX {
        return (distance as f64 * SOLID_SPACING_FACTOR_MAX + 0.5).floor() as i64;
    }
    distance_new
}

/// Scan a single ExPolygon and produce fill segments.
///
/// Each ExPolygon is scanned independently using its own bounding-box center
/// as the reference point (AC-3 invariant). Scan rows use a half-open grid:
/// `scan_y` starts at `rmin_y`, advances by the effective spacing, and emits
/// while `scan_y < rmax_y`, yielding `ceil(height / spacing)` rows. The
/// half-open vertex test (include at min_y, exclude at max_y) prevents
/// double-counting at polygon vertices (AC-N1).
///
/// When `adjust_for_solid` is true, the line spacing is adjusted via
/// `adjust_solid_spacing` so that the polygon is divided evenly.
#[allow(clippy::too_many_arguments)]
fn scan_expolygon(
    expoly: &ExPolygon,
    line_spacing: i64,
    cos_a: f64,
    sin_a: f64,
    z: f32,
    speed_factor: f32,
    flow_factor: f32,
    role: &ExtrusionRole,
    line_width: f32,
    adjust_for_solid: bool,
    x_shift: i64,
) -> Vec<ExtrusionPath3D> {
    if line_spacing <= 0 {
        return Vec::new();
    }

    // Collect edges from contour and holes. Inlined per the packet 134 design
    // (replaces the previous `collect_edges` free function).
    let mut edges: Vec<(i64, i64, i64, i64)> = Vec::new();
    let contour_pts = &expoly.contour.points;
    let n = contour_pts.len();
    if n >= 2 {
        for i in 0..n {
            let j = (i + 1) % n;
            let p_i = &contour_pts[i];
            let p_j = &contour_pts[j];
            edges.push((p_i.x, p_i.y, p_j.x, p_j.y));
        }
    }
    for hole in &expoly.holes {
        let pts = &hole.points;
        let m = pts.len();
        if m >= 2 {
            for i in 0..m {
                let j = (i + 1) % m;
                let p_i = &pts[i];
                let p_j = &pts[j];
                edges.push((p_i.x, p_i.y, p_j.x, p_j.y));
            }
        }
    }
    if edges.is_empty() {
        return Vec::new();
    }

    // Compute bbox center of this expolygon in working (unrotated) space.
    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for &(x1, y1, x2, y2) in &edges {
        min_x = min_x.min(x1).min(x2);
        max_x = max_x.max(x1).max(x2);
        min_y = min_y.min(y1).min(y2);
        max_y = max_y.max(y1).max(y2);
    }
    if min_x >= max_x || min_y >= max_y {
        return Vec::new();
    }
    let refpt_x = min_x + (max_x - min_x) / 2;
    let refpt_y = min_y + (max_y - min_y) / 2;

    // Translate to refpt-centered, then rotate by -angle.
    let cos_neg = cos_a;
    let sin_neg = -sin_a;
    let mut rotated_edges: Vec<(i64, i64, i64, i64)> = Vec::with_capacity(edges.len());
    for &(x1, y1, x2, y2) in &edges {
        let (rx1, ry1) = rotate_point(x1 - refpt_x, y1 - refpt_y, cos_neg, sin_neg);
        let (rx2, ry2) = rotate_point(x2 - refpt_x, y2 - refpt_y, cos_neg, sin_neg);
        rotated_edges.push((rx1, ry1, rx2, ry2));
    }

    // Bbox in rotated space.
    let (mut rmin_y, mut rmax_y) = (i64::MAX, i64::MIN);
    for &(_, ry1, _, ry2) in &rotated_edges {
        rmin_y = rmin_y.min(ry1).min(ry2);
        rmax_y = rmax_y.max(ry1).max(ry2);
    }
    if rmin_y >= rmax_y {
        return Vec::new();
    }

    // For solid roles, adjust spacing so the polygon is divided evenly.
    let effective_spacing = if adjust_for_solid {
        adjust_solid_spacing(rmax_y - rmin_y, line_spacing)
    } else {
        line_spacing
    };

    let mut paths = Vec::new();
    let mut scan_y = rmin_y;

    while scan_y < rmax_y {
        let mut x_intersections: Vec<i64> = Vec::new();

        for &(rx1, ry1, rx2, ry2) in &rotated_edges {
            // Skip horizontal edges.
            if ry1 == ry2 {
                continue;
            }
            let (lo, hi) = if ry1 < ry2 { (ry1, ry2) } else { (ry2, ry1) };
            // Half-open: include at min_y, exclude at max_y.
            if scan_y < lo || scan_y >= hi {
                continue;
            }
            let t = (scan_y - ry1) as f64 / (ry2 - ry1) as f64;
            let x = rx1 as f64 + t * (rx2 - rx1) as f64;
            x_intersections.push(x.round() as i64);
        }

        x_intersections.sort();

        let mut i = 0;
        while i + 1 < x_intersections.len() {
            let x_start = x_intersections[i];
            let x_end = x_intersections[i + 1];

            // Skip degenerate zero-length segments.
            if x_start == x_end {
                i += 2;
                continue;
            }

            // Rotate back by +angle about refpt. The x_shift is applied
            // here (in world space) so that the output endpoints shift
            // by `x_shift` units, matching OrcaSlicer's `pattern_shift`
            // semantics (FillRectilinear.cpp:3023-3024).
            let (sx, sy) = rotate_point(x_start, scan_y, cos_a, sin_a);
            let (ex, ey) = rotate_point(x_end, scan_y, cos_a, sin_a);

            let start = Point3WithWidth {
                x: slicer_ir::units_to_mm(sx + refpt_x + x_shift),
                y: slicer_ir::units_to_mm(sy + refpt_y),
                z,
                width: line_width,
                flow_factor,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            };
            let end = Point3WithWidth {
                x: slicer_ir::units_to_mm(ex + refpt_x + x_shift),
                y: slicer_ir::units_to_mm(ey + refpt_y),
                z,
                width: line_width,
                flow_factor,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            };

            paths.push(ExtrusionPath3D {
                points: vec![start, end],
                role: role.clone(),
                speed_factor,
                tool_index: None,
                order_lock: None,
            });

            i += 2;
        }

        scan_y += effective_spacing;
    }

    paths
}

/// Rotate a point by angle. cos_a, sin_a are cos/sin of the rotation angle.
/// x' = x*cos - y*sin, y' = x*sin + y*cos
fn rotate_point(x: i64, y: i64, cos_a: f64, sin_a: f64) -> (i64, i64) {
    let xf = x as f64;
    let yf = y as f64;
    let rx = (xf * cos_a - yf * sin_a).round() as i64;
    let ry = (xf * sin_a + yf * cos_a).round() as i64;
    (rx, ry)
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
    use slicer_ir::{ConfigKey, ConfigValue};
    use std::collections::HashMap;

    /// Item-11 migration (packet 06 5c'): the classified reads in
    /// `from_config` are now `require_*`, so this view holds every key that
    /// path reads, at the manifest-default values (rectilinear-infill.toml
    /// [config.schema]). Percent-typed keys hold their resolved absolute
    /// values (`bridge_density` "100%" → 1.0 against the identity base;
    /// `internal_bridge_speed` "150%" → 37.5 against bridge_speed 25.0).
    /// `line_width` holds its post-expansion default (1.125 ×
    /// nozzle_diameter): the raw manifest default 0 is the auto sentinel
    /// the host expands at Phase B (slicer-config
    /// `expand_automatic_values`), and `resolve_role_width` no longer
    /// expands — a raw 0 cancels every emission via the spacing gate.
    #[test]
    fn from_config_defaults() {
        let mut fields: HashMap<ConfigKey, ConfigValue> = HashMap::new();
        // Canonical percent key: 20 = 20%.
        fields.insert(
            "sparse_infill_density".to_string(),
            ConfigValue::Float(20.0),
        );
        fields.insert("infill_direction".to_string(), ConfigValue::Float(45.0));
        fields.insert("line_width".to_string(), ConfigValue::Float(0.45));
        fields.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.4));
        fields.insert("bridge_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert(
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert(
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert(
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert(
            "sparse_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert("bridge_density".to_string(), ConfigValue::Float(1.0));
        fields.insert("bridge_speed".to_string(), ConfigValue::Float(25.0));
        fields.insert("bridge_flow".to_string(), ConfigValue::Float(1.0));
        fields.insert("thick_bridges".to_string(), ConfigValue::Bool(false));
        fields.insert(
            "internal_bridge_density".to_string(),
            ConfigValue::Float(1.0),
        );
        fields.insert(
            "internal_bridge_speed".to_string(),
            ConfigValue::Float(37.5),
        );
        fields.insert("internal_bridge_flow".to_string(), ConfigValue::Float(1.0));
        fields.insert(
            "thick_internal_bridges".to_string(),
            ConfigValue::Bool(true),
        );
        fields.insert("top_surface_speed".to_string(), ConfigValue::Float(60.0));
        fields.insert(
            "internal_solid_infill_speed".to_string(),
            ConfigValue::Float(60.0),
        );
        fields.insert("sparse_infill_speed".to_string(), ConfigValue::Float(60.0));
        fields.insert(
            "dont_filter_internal_bridges".to_string(),
            ConfigValue::Bool(false),
        );
        fields.insert(
            "enable_extra_bridge_layer".to_string(),
            ConfigValue::Bool(false),
        );
        fields.insert("internal_bridge_angle".to_string(), ConfigValue::Float(0.0));
        fields.insert("fill_multiline".to_string(), ConfigValue::Int(1));
        let config = ConfigView::from_map(fields);
        let module = RectilinearInfill::from_config(&config).unwrap();
        assert!((module.density - 0.2).abs() < 0.001);
        // Packet 185 (AC-5): the view holds line_width at its post-expansion
        // auto width (1.125 × nozzle_diameter = 0.45 at the module's fixed
        // 0.4 mm nozzle), not the legacy 0.4 mm default.
        assert!((module.line_width - 0.45).abs() < 0.001);
    }

    fn bound_config() -> ConfigView {
        let mut fields: HashMap<ConfigKey, ConfigValue> = HashMap::new();
        fields.insert(
            "sparse_infill_density".to_string(),
            ConfigValue::Float(20.0),
        );
        fields.insert("infill_direction".to_string(), ConfigValue::Float(45.0));
        fields.insert("line_width".to_string(), ConfigValue::Float(0.45));
        fields.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.4));
        fields.insert("bridge_line_width".to_string(), ConfigValue::Float(0.0));
        fields.insert(
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert(
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert(
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert(
            "sparse_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        );
        fields.insert("bridge_density".to_string(), ConfigValue::Float(1.0));
        fields.insert("bridge_speed".to_string(), ConfigValue::Float(25.0));
        fields.insert("bridge_flow".to_string(), ConfigValue::Float(1.0));
        fields.insert("thick_bridges".to_string(), ConfigValue::Bool(false));
        fields.insert(
            "internal_bridge_density".to_string(),
            ConfigValue::Float(1.0),
        );
        fields.insert(
            "internal_bridge_speed".to_string(),
            ConfigValue::Float(37.5),
        );
        fields.insert("internal_bridge_flow".to_string(), ConfigValue::Float(1.0));
        fields.insert(
            "thick_internal_bridges".to_string(),
            ConfigValue::Bool(true),
        );
        fields.insert("top_surface_speed".to_string(), ConfigValue::Float(60.0));
        fields.insert(
            "internal_solid_infill_speed".to_string(),
            ConfigValue::Float(60.0),
        );
        fields.insert("sparse_infill_speed".to_string(), ConfigValue::Float(60.0));
        fields.insert(
            "dont_filter_internal_bridges".to_string(),
            ConfigValue::Bool(false),
        );
        fields.insert(
            "enable_extra_bridge_layer".to_string(),
            ConfigValue::Bool(false),
        );
        fields.insert("internal_bridge_angle".to_string(), ConfigValue::Float(0.0));
        fields.insert("fill_multiline".to_string(), ConfigValue::Int(1));
        ConfigView::from_map(fields)
    }

    fn rectangle(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
        ExPolygon {
            contour: slicer_ir::Polygon {
                points: vec![
                    slicer_ir::Point2::from_mm(x0, y0),
                    slicer_ir::Point2::from_mm(x1, y0),
                    slicer_ir::Point2::from_mm(x1, y1),
                    slicer_ir::Point2::from_mm(x0, y1),
                ],
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn combined_height_scales_combined_sparse_keeps_remainder_and_wall_height() {
        let config = bound_config();
        let module = RectilinearInfill::from_config(&config).unwrap();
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
        region.set_combined_sparse_infill_areas(vec![rectangle(0.0, 0.0, 5.0, 10.0)]);
        region.set_sparse_infill_void_areas(vec![rectangle(5.0, 0.0, 7.0, 10.0)]);
        region.set_sparse_infill_height_mm(Some(0.4));
        region.set_top_solid_fill(vec![rectangle(0.0, 10.0, 10.0, 12.0)]);
        let mut output = InfillOutputBuilder::new();
        module
            .run_infill(
                1,
                &[region],
                &PaintRegionLayerView::new(0),
                &mut output,
                &config,
            )
            .expect("rectilinear run");
        let sparse = output.sparse_paths();
        assert!(!sparse.is_empty());
        let mut combined_paths = 0usize;
        let mut remainder_paths = 0usize;
        for path in sparse {
            let min_x = path
                .points
                .iter()
                .map(|p| p.x)
                .fold(f32::INFINITY, f32::min);
            let max_x = path
                .points
                .iter()
                .map(|p| p.x)
                .fold(f32::NEG_INFINITY, f32::max);
            let flow = path.points[0].flow_factor;
            if max_x <= 5.05 {
                combined_paths += 1;
                assert!(
                    (flow - 2.0).abs() < 1e-4,
                    "combined path flow factor must scale summed/effective height, got {flow}"
                );
            } else {
                assert!(
                    min_x >= 6.95,
                    "no sparse path may enter the void zone [5,7]: min_x={min_x} max_x={max_x}"
                );
                remainder_paths += 1;
                assert!(
                    (flow - 1.0).abs() < 1e-4,
                    "uncombined remainder keeps layer height, got flow {flow}"
                );
            }
        }
        assert!(combined_paths > 0, "combined area must emit sparse paths");
        assert!(
            remainder_paths > 0,
            "uncombined remainder must emit sparse paths"
        );
        let solid = output.solid_paths();
        assert!(
            !solid.is_empty(),
            "top solid fill must emit wall-role paths"
        );
        assert!(
            solid
                .iter()
                .flat_map(|path| &path.points)
                .all(|point| (point.flow_factor - 1.0).abs() < 1e-4),
            "solid wall roles keep the original per-layer height"
        );
    }
}
