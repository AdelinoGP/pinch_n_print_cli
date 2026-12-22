// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Flow.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Flow math for perimeter wall emission (T-050, packet 105).
//!
//! Ported from OrcaSlicer's `Flow::new_from_width_height` (a minimal subset).
//! Pinch 'n Print units: 1 unit = 100 nm; all widths/heights in mm at this boundary.
//!
//! The OrcaSlicer formula for extrusion spacing from a given line width:
//!
//! ```text
//! spacing = width - layer_height * (1.0 - PI / 4.0)
//! ```
//!
//! (OrcaSlicer `libslic3r/Flow.cpp` — `Flow::rounded_rectangle_extrusion_spacing`.)
//! The formula is unconditional: there is no nozzle-diameter clamp and no
//! width-versus-layer-height guard. For the common case
//! `width == nozzle_diameter == 0.4 mm` and `layer_height == 0.2 mm`,
//! the formula yields:
//!
//! ```text
//! spacing = 0.4 - 0.2 * (1.0 - PI/4.0)
//!         = 0.4 - 0.2 * 0.2146
//!         = 0.4 - 0.0429
//!         = 0.3571 mm
//! ```
//!
//! Pinch 'n Print stores all width / height inputs in mm; the function returns mm.
//!
//! The distinct outer / inner widths (T-051) and the canonical
//! `ext_perimeter_spacing2 = (outer + inner) / 2` (T-052) and
//! `perimeter_spacing = inner` (T-052) arithmetic live in `perimeter_utils`.

pub use slicer_ir::ExtrusionRole;

/// Error returned when the flow formula produces a non-positive spacing —
/// the Rust analog of canonical `FlowErrorNegativeSpacing` (`Flow.hpp`, a
/// `Slic3r::InvalidArgument`): canonical throws and the slice aborts with a
/// config diagnosis, so callers here must treat this as slice-fatal (the non-positive flow spacing slice-fatal contract).
#[derive(Debug, Clone, PartialEq)]
pub struct NegativeSpacingError {
    /// The line width (mm) that was too small.
    pub width_mm: f32,
    /// The layer height (mm) it was paired with.
    pub layer_height_mm: f32,
    /// The non-positive result: `width − layer_height·(1 − π/4)`.
    pub spacing_mm: f32,
}

impl std::fmt::Display for NegativeSpacingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let threshold = self.layer_height_mm * (1.0 - core::f32::consts::PI / 4.0);
        write!(
            f,
            "line width {:.2}mm is too small for layer height {:.2}mm: extrusion spacing \
             would be {:.2}mm (width must exceed layer_height*(1 - pi/4) = {:.2}mm). \
             Increase the wall line width or reduce layer height.",
            self.width_mm, self.layer_height_mm, self.spacing_mm, threshold
        )
    }
}

impl std::error::Error for NegativeSpacingError {}

/// Convert an extrusion line width (mm) to inter-wall spacing (mm) per OrcaSlicer's
/// `Flow::rounded_rectangle_extrusion_spacing`:
///
/// `spacing = width - layer_height * (1.0 - PI / 4.0)`
///
/// Errors **iff** the result is non-positive — the single canonical rejection
/// rule (canonical throws `FlowErrorNegativeSpacing` there; Rust has no
/// exceptions, so `Result` is the throw analog). There is no other guard: a
/// non-positive `width` or `layer_height` yields a non-positive spacing and is
/// covered by the same rule (canonical relies on upstream config validation,
/// as does PnP — manifest `[min, max]` ranges enforced at config resolution).
///
/// Canonical's formula does not reference the nozzle; a former vestigial
/// `nozzle_diameter` parameter was removed with the non-positive flow spacing slice-fatal contract so the signature cannot
/// re-grow a nozzle clamp unnoticed.
pub fn line_width_to_spacing(width: f32, layer_height: f32) -> Result<f32, NegativeSpacingError> {
    let pi_minus_quarter = 1.0_f32 - core::f32::consts::PI / 4.0_f32;
    let spacing = width - layer_height * pi_minus_quarter;
    if spacing <= 0.0 {
        Err(NegativeSpacingError {
            width_mm: width,
            layer_height_mm: layer_height,
            spacing_mm: spacing,
        })
    } else {
        Ok(spacing)
    }
}

/// Inverse of `line_width_to_spacing` (approximate). Returns the line width that
/// produces the given spacing under the OrcaSlicer formula.
///
/// `width = spacing + layer_height * (1.0 - PI / 4.0)`, clamped to `>= spacing`.
/// Used by gap-fill consumers that need a width matching the resolved spacing.
pub fn flow_to_width(spacing: f32, layer_height: f32) -> f32 {
    if spacing <= 0.0 || layer_height <= 0.0 {
        return 0.0;
    }
    let pi_minus_quarter = 1.0_f32 - core::f32::consts::PI / 4.0_f32;
    (spacing + layer_height * pi_minus_quarter).max(spacing)
}

/// Flow-rate multiplier applied to bridging extrusions (packet 149 D4;
/// packet 150 step 5 closes D-104g's `thick_bridges` stub).
///
/// Mirrors OrcaSlicer's `LayerRegion.cpp` `bridging_flow`. The non-thick
/// branch applies `bridge_flow_ratio` directly (the real formula is
/// `base_flow.with_flow_ratio(bridge_flow_ratio)` — `bridge_flow_ratio` is a
/// ratio applied on top of the base flow, not a standalone constant; PnP's
/// per-vertex `flow_factor` model applies the ratio as-is).
///
/// The `thick_bridges == true` branch now computes OrcaSlicer's
/// round-cross-section flow factor: a bridge is extruded as a round thread
/// of diameter `dmr = nozzle_diameter * sqrt(bridge_flow_ratio)`
/// (`Flow::bridging_flow`, `Flow.hpp`/`Flow.cpp`), and the returned factor is
/// that thread's cross-section area relative to a flat bead of the given
/// `bead_width` × `layer_height`:
///
/// ```text
/// dmr = nozzle_diameter * sqrt(bridge_flow_ratio)
/// factor = (PI * dmr^2 / 4) / (bead_width * layer_height)
/// ```
///
/// `nozzle_diameter`, `bead_width`, and `layer_height` must all be in the
/// same unit (mm at all current call sites) — the result is a dimensionless
/// area ratio, so a unit mismatch between them silently produces the wrong
/// factor. Sanity case: nozzle=0.4mm, bridge_flow_ratio=1.0, bead_width=0.4mm,
/// layer_height=0.2mm → dmr=0.4mm → factor ≈ 1.5708.
///
/// Degenerate inputs (`bead_width <= 0`, `layer_height <= 0`, or
/// `nozzle_diameter <= 0`) fall back to the non-thick behavior
/// (`bridge_flow_ratio`) rather than dividing by zero / producing NaN.
pub fn bridging_flow(
    bridge_flow_ratio: f32,
    thick_bridges: bool,
    nozzle_diameter: f32,
    bead_width: f32,
    layer_height: f32,
) -> f32 {
    if thick_bridges {
        if bead_width <= 0.0 || layer_height <= 0.0 || nozzle_diameter <= 0.0 {
            return bridge_flow_ratio;
        }
        let dmr = nozzle_diameter * bridge_flow_ratio.sqrt();
        core::f32::consts::PI * dmr * dmr / (4.0 * bead_width * layer_height)
    } else {
        bridge_flow_ratio
    }
}

/// Extra spacing (mm) applied to round bridge threads.
///
/// This is OrcaSlicer's `Flow.hpp` `BRIDGE_EXTRA_SPACING` constant.
pub const BRIDGE_EXTRA_SPACING_MM: f32 = 0.05;

/// Resolved diameter and spacing for a canonical bridge extrusion, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgingFlowSpec {
    /// Diameter of the round bridge thread, in millimetres.
    pub thread_diameter_mm: f32,
    /// Spacing between bridge lines, in millimetres.
    pub spacing_mm: f32,
}

/// Add OrcaSlicer's fixed extra spacing to a round bridge-thread diameter.
pub fn bridge_extrusion_spacing(thread_diameter_mm: f32) -> f32 {
    thread_diameter_mm + BRIDGE_EXTRA_SPACING_MM
}

/// Resolve canonical bridge-thread diameter and spacing, in mm.
///
/// A non-positive bridge line width is the unset sentinel and falls back to
/// the nozzle diameter. A positive bridge flow ratio scales the diameter by
/// its square root, matching OrcaSlicer's `LayerRegion::bridging_flow` and
/// `Flow::bridging_flow`.
pub fn canonical_bridging_flow(
    bridge_line_width: f32,
    bridge_flow_ratio: f32,
    nozzle_diameter: f32,
) -> BridgingFlowSpec {
    let base_diameter = if bridge_line_width > 0.0 {
        bridge_line_width
    } else {
        nozzle_diameter
    };
    let thread_diameter_mm = if bridge_flow_ratio > 0.0 {
        base_diameter * bridge_flow_ratio.sqrt()
    } else {
        base_diameter
    };
    BridgingFlowSpec {
        thread_diameter_mm,
        spacing_mm: bridge_extrusion_spacing(thread_diameter_mm),
    }
}

/// Resolved line-width inputs used by [`resolve_role_width`].
///
/// A width of zero means that the corresponding setting is absent or unset.
/// Widths are in millimetres, matching the rest of this module.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoleWidthContext {
    /// Base line width in millimetres.
    pub line_width: f32,
    /// Nozzle diameter in millimetres.
    pub nozzle_diameter: f32,
    /// Bridge line width in millimetres.
    pub bridge_line_width: f32,
    /// First-layer line width in millimetres after host-side float-or-percent
    /// resolution; zero remains the auto sentinel.
    pub initial_layer_line_width: f32,
    /// Outer-wall line width in millimetres.
    pub outer_wall_line_width: f32,
    /// Inner-wall line width in millimetres.
    pub inner_wall_line_width: f32,
    /// Top-surface line width in millimetres.
    pub top_surface_line_width: f32,
    /// Internal solid-infill line width in millimetres.
    pub internal_solid_infill_line_width: f32,
    /// Sparse-infill line width in millimetres.
    pub sparse_infill_line_width: f32,
}

/// Resolve the line width for an extrusion role using canonical precedence.
///
/// Bridge and first-layer overrides take precedence over role-specific widths.
/// A zero role width falls through to the already-expanded base line width.
pub fn resolve_role_width(
    role: ExtrusionRole,
    first_layer: bool,
    bridge: bool,
    context: &RoleWidthContext,
) -> f32 {
    if bridge && context.bridge_line_width > 0.0 {
        return context.bridge_line_width;
    }

    if first_layer && context.initial_layer_line_width > 0.0 {
        return context.initial_layer_line_width;
    }

    let role_width = match role {
        ExtrusionRole::OuterWall => context.outer_wall_line_width,
        ExtrusionRole::InnerWall | ExtrusionRole::ThinWall | ExtrusionRole::GapFill => {
            context.inner_wall_line_width
        }
        ExtrusionRole::TopSolidInfill => context.top_surface_line_width,
        ExtrusionRole::BottomSolidInfill | ExtrusionRole::InternalSolidInfill => {
            context.internal_solid_infill_line_width
        }
        ExtrusionRole::SparseInfill => context.sparse_infill_line_width,
        ExtrusionRole::BridgeInfill => context.bridge_line_width,
        _ => 0.0,
    };

    if role_width > 0.0 {
        role_width
    } else {
        context.line_width
    }
}

/// Bridge-flow inputs shared by the infill modules that emit a resolved bead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeFlowRequest {
    /// Configured bridge flow ratio.
    pub flow_ratio: f32,
    /// Whether to use the round-thread bridge cross-section.
    pub thick_bridges: bool,
    /// Whether the emission is on the first layer.
    pub first_layer: bool,
    /// Layer height in millimetres.
    pub layer_height_mm: f32,
}

/// Resolve the emitted bridge bead and round-thread base, then compute flow.
///
/// A positive bridge line width makes the resolved bridge bead the thread
/// base. When that setting is unset, the nozzle is the thread base while the
/// emitted bead still follows [`resolve_role_width`]'s first-layer and line-
/// width fallback rules. The cross-section formula remains owned by
/// [`bridging_flow`].
pub fn bridge_flow_factor(context: &RoleWidthContext, request: &BridgeFlowRequest) -> f32 {
    let emitted_bead = resolve_role_width(
        ExtrusionRole::BridgeInfill,
        request.first_layer,
        true,
        context,
    );
    let thread_base = if context.bridge_line_width > 0.0 {
        emitted_bead
    } else {
        context.nozzle_diameter
    };
    bridging_flow(
        request.flow_ratio,
        request.thick_bridges,
        thread_base,
        emitted_bead,
        request.layer_height_mm,
    )
}
