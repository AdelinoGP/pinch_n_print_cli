//! G-code emission: `LayerCollectionIR` → `GCodeIR`.
//!
//! This module hosts the [`GCodeEmitter`] trait and the canonical
//! [`DefaultGCodeEmitter`] implementation extracted from
//! `crates/slicer-runtime/src/gcode_emit.rs` (packet 86).
//!
//! Emit behavior (from docs/02_ir_schemas.md, docs/04_host_scheduler.md):
//! - Walk `LayerCollectionIR` in Z-sorted order (already sorted by LayerFinalization)
//! - Convert `PrintEntity.path` (ExtrusionPath3D) → `GCodeCommand::Move`
//! - Insert `GCodeCommand::ToolChange` where `ToolChange` appears
//! - Insert Z-hop travel moves where `ZHop` appears
//! - Build `PrintMetadata` (estimated time, filament used, layer count, slicer version)
//!
//! OrcaSlicer references:
//! - OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp — G-code emission patterns
//! - OrcaSlicerDocumented/tests/fff_print/test_gcodewriter.cpp — test patterns

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use rayon::prelude::*;
use slicer_ir::feedrate::resolve_internal_bridge_speed_mm;
use slicer_ir::resolved_config::{
    JerkConfig, MachineLimitPair, PowerLossRecoveryMode, ResolvedFloatOrPercent,
};
use slicer_ir::FeedrateConfig;
use slicer_ir::{
    ConfigValue, ExtrusionRole, GCodeCommand, GCodeIR, LayerAnnotationKind, LayerCollectionIR,
    ObjectMesh, Point3WithWidth, PrintEntity, PrintMetadata, PrintSequence, ResolvedConfig,
    TravelMove,
};

use crate::arc_fitter::{self, ArcRun, RunSegment, RunStart};
use crate::compat::{self, CompatProfile};
use crate::error::{GCodeEmitError, PRINTER_TIMING_NEGATIVE};
use crate::estimator::{EstimatorLimits, PrintEstimate};
use crate::flavor::GcodeFlavor;
use crate::serialize::{format_xyz, tolerance_for_role};
use crate::spiral_vase::{emitted_e_accumulator, SpiralVase};

/// Flush a pending arc-fitting candidate run into `commands`: arcs become
/// `G2`/`G3` `Raw` commands, runs that cannot fit stay linear `Move`s.
fn flush_arc_run(
    arc_run: &mut Option<ArcRun>,
    role: &ExtrusionRole,
    relative: bool,
    xy_decimals: u32,
    resolution_mm: f64,
    commands: &mut Vec<GCodeCommand>,
) {
    if let Some(run) = arc_run.take() {
        if !run.is_empty() {
            arc_fitter::emit_run(&run, role, relative, xy_decimals, resolution_mm, commands);
        }
    }
}

/// Cached print estimate produced by `DefaultGCodeEmitter::emit_from_reconciled_layers`,
/// keyed by the exact `(EstimatorLimits, tool_diameters)` inputs used to compute it.
pub type CachedEmitEstimate = (PrintEstimate, EstimatorLimits, BTreeMap<u32, f32>);

thread_local! {
    static LAST_EMIT_ESTIMATE: RefCell<Option<CachedEmitEstimate>> = const { RefCell::new(None) };
}

/// Take (and clear) the `PrintEstimate` stashed by the most recent
/// `DefaultGCodeEmitter` run on this thread.
pub fn take_last_emit_estimate() -> Option<CachedEmitEstimate> {
    LAST_EMIT_ESTIMATE.with(|cell| cell.borrow_mut().take())
}

fn stash_last_emit_estimate(estimate: CachedEmitEstimate) {
    LAST_EMIT_ESTIMATE.with(|cell| *cell.borrow_mut() = Some(estimate));
}

/// Minimum layer count before `emit_gcode_owned` uses coarse-chunk parallel drop.
const PARALLEL_DROP_MIN_LAYERS: usize = 32;
/// Minimum total entity count before `emit_gcode_owned` uses coarse-chunk parallel drop.
const PARALLEL_DROP_MIN_ENTITIES: usize = 4_000;
/// Target coarse chunk count for parallel layer teardown (bounds allocator lock contention).
const PARALLEL_DROP_TARGET_CHUNKS: usize = 6;

/// Zero-alloc in-place Douglas-Peucker + short-segment pruning directly over
/// `&[Point3WithWidth]`, writing the surviving original indices into `out`.
///
/// Matches `simplify_polyline_mm` followed by `drop_short_segments_mm` bit-for-bit
/// without allocating intermediate `Vec<(f32, f32)>` buffers per entity.
pub(crate) fn simplify_and_prune_indices(
    points: &[slicer_ir::Point3WithWidth],
    tol: f32,
    min_len: f32,
    is_travel: bool,
    keep_buf: &mut Vec<bool>,
    stack_buf: &mut Vec<(usize, usize)>,
    out: &mut Vec<usize>,
) {
    out.clear();
    let n = points.len();
    if n == 0 {
        return;
    }
    if n <= 2 {
        for i in 0..n {
            out.push(i);
        }
        return;
    }

    let do_dp = tol > 0.0;
    let do_prune = min_len > 0.0 && !is_travel;

    if !do_dp && !do_prune {
        for i in 0..n {
            out.push(i);
        }
        return;
    }

    let last = n - 1;
    if do_dp {
        keep_buf.clear();
        keep_buf.resize(n, false);
        keep_buf[0] = true;
        keep_buf[last] = true;

        let tol_sq = tol * tol;
        stack_buf.clear();
        stack_buf.push((0, last));

        while let Some((start, end)) = stack_buf.pop() {
            if end - start < 2 {
                continue;
            }
            let sx = points[start].x;
            let sy = points[start].y;
            let ex = points[end].x;
            let ey = points[end].y;
            let dx = ex - sx;
            let dy = ey - sy;
            let chord_len_sq = dx * dx + dy * dy;

            let mut max_dist_sq = 0.0f32;
            let mut max_idx = start + 1;

            for (i, pt) in points.iter().enumerate().take(end).skip(start + 1) {
                let dist_sq = if chord_len_sq == 0.0 {
                    let ox = pt.x - sx;
                    let oy = pt.y - sy;
                    ox * ox + oy * oy
                } else {
                    let cross = dx * (pt.y - sy) - dy * (pt.x - sx);
                    cross * cross / chord_len_sq
                };
                if dist_sq > max_dist_sq {
                    max_dist_sq = dist_sq;
                    max_idx = i;
                }
            }

            if max_dist_sq > tol_sq {
                keep_buf[max_idx] = true;
                stack_buf.push((start, max_idx));
                stack_buf.push((max_idx, end));
            }
        }
    }

    if !do_prune {
        for (i, &kept) in keep_buf.iter().enumerate() {
            if kept {
                out.push(i);
            }
        }
        return;
    }

    let min_len_sq = min_len * min_len;
    out.push(0);
    let mut last_x = points[0].x;
    let mut last_y = points[0].y;

    if do_dp {
        for i in 1..last {
            if !keep_buf[i] {
                continue;
            }
            let px = points[i].x;
            let py = points[i].y;
            let dx = px - last_x;
            let dy = py - last_y;
            if dx * dx + dy * dy >= min_len_sq {
                out.push(i);
                last_x = px;
                last_y = py;
            }
        }
    } else {
        for i in 1..last {
            let px = points[i].x;
            let py = points[i].y;
            let dx = px - last_x;
            let dy = py - last_y;
            if dx * dx + dy * dy >= min_len_sq {
                out.push(i);
                last_x = px;
                last_y = py;
            }
        }
    }
    out.push(last);
}

/// Maximum plausible number of extruder/tool slots.
///
/// `filament_per_tool` is sized as a dense `Vec<f32>` indexed by tool id.
/// A corrupted or garbage `region_id` (e.g. 2,664,076,552) would cause a
/// ~9.9 GiB allocation.  We cap the tool index at this value and return a
/// typed `GCodeEmitError::ToolIndexOutOfRange` instead.
///
/// 1 024 covers all known consumer/industrial multi-material systems and
/// leaves orders-of-magnitude headroom above realistic max (≤ 256 tools)
/// while still rejecting any garbage value.
const MAX_PLAUSIBLE_TOOLS: u32 = 1_024;

/// Trait for GCode emission (host-built-in).
///
/// Implementations consume a `&[LayerCollectionIR]` and produce a `GCodeIR`.
/// The blackboard is intentionally *not* part of this trait: the empirical
/// audit performed in packet 86 / Step 1 confirmed the default implementation
/// never reads from it.
pub trait GCodeEmitter {
    /// Emit GCode IR from layer collections.
    fn emit_gcode(&self, layer_irs: &[LayerCollectionIR]) -> Result<GCodeIR, GCodeEmitError>;

    /// Emit GCode IR from layer collections the caller hands over.
    ///
    /// Behaviour is identical to [`Self::emit_gcode`]; the difference is that
    /// an implementation may consume the owned vector instead of copying it
    /// (the default implementation simply borrows it and drops it after).
    /// `DefaultGCodeEmitter` overrides this to run cross-layer tool rotation on
    /// the caller's own vector, which removes one whole-print clone and one
    /// whole-print drop per slice on collections with many small allocations
    /// (supports-on jobs; see the perf-vs-orca map's t90 take).
    fn emit_gcode_owned(
        &self,
        layer_irs: Vec<LayerCollectionIR>,
    ) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_gcode(&layer_irs)
    }

    /// Emit GCode IR from layer collections together with the mesh's objects.
    ///
    /// `objects` is `MeshIR.objects` in `MeshIR` order. The default
    /// implementation ignores it and calls [`Self::emit_gcode`], so every
    /// emitter that only implements `emit_gcode` keeps compiling and behaving
    /// identically. `DefaultGCodeEmitter` overrides this to drive object-major
    /// emission under `print_sequence = "by object"` (packet 58), which needs
    /// the object list the layer collections do not carry.
    fn emit_gcode_for(
        &self,
        layer_irs: &[LayerCollectionIR],
        _objects: &[ObjectMesh],
    ) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_gcode(layer_irs)
    }

    /// [`Self::emit_gcode_for`] with the caller's collection handed over.
    ///
    /// The default implementation ignores `objects` and calls
    /// [`Self::emit_gcode_owned`]; `DefaultGCodeEmitter` overrides it with the
    /// same owning path as [`Self::emit_gcode_owned`].
    fn emit_gcode_owned_for(
        &self,
        layer_irs: Vec<LayerCollectionIR>,
        _objects: &[ObjectMesh],
    ) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_gcode_owned(layer_irs)
    }

    /// Resolved travel feedrate in mm/min for finalization-aware travel inserts.
    /// `None` means the caller should fall back to whatever resolution path it owns.
    fn travel_feedrate_mm_per_min(&self) -> Option<f32> {
        None
    }

    /// Resolved travel feedrate in mm/min for finalization-aware travel
    /// inserts on `layer_index`.
    ///
    /// Canonical `GCodeWriter.cpp` selects `initial_layer_travel_speed` for the
    /// first layer (`m_is_first_layer`) and `travel_speed` afterwards. The
    /// default layer-unaware implementation delegates to
    /// [`Self::travel_feedrate_mm_per_min`].
    fn travel_feedrate_for_layer_mm_per_min(&self, _layer_index: u32) -> Option<f32> {
        self.travel_feedrate_mm_per_min()
    }

    /// Whether this emitter should retain structured layers for Preview IR.
    ///
    /// The default is false so existing emitters and legacy slices pay no
    /// whole-print clone cost.
    fn preview_capture_enabled(&self) -> bool {
        false
    }
}

/// Default GCode emitter (host-built-in).
///
/// Converts `LayerCollectionIR` to `GCodeIR` by walking layers in Z-sorted order,
/// converting print entities to move commands, and inserting tool changes and Z-hops.
pub struct DefaultGCodeEmitter {
    /// Slicer version string to include in metadata.
    slicer_version: String,
    /// Feedrate configuration.
    feedrate_config: FeedrateConfig,
    /// Decimal places for XYZ coordinate values in emitted GCode comments (default 3).
    gcode_xy_decimals: u32,
    /// Resolved slicer config for precision / simplification parameters.
    resolved_config: ResolvedConfig,
    /// Per-tool/extruder config overlays keyed by `tool_index`
    /// (`tool_config:<idx>:<key>`). Applied at emit time for tool-resolvable
    /// settings (e.g. `retract_length`) since the entity's tool is only known
    /// here, not at region-mapping. Empty → global behaviour unchanged.
    tool_configs: std::collections::BTreeMap<u32, ResolvedConfig>,
    /// Per-extruder resolved configs keyed by physical extruder index
    /// (ADR-0075). Supplies the per-extruder `extruder_offset` read at emit
    /// time; empty falls back to `resolved_config`.
    extruder_configs: BTreeMap<u32, ResolvedConfig>,
    /// Tool -> extruder map (`filament_map`, ADR-0075). Empty maps every tool
    /// to extruder 0, matching the single-extruder default.
    filament_map: Vec<u32>,
    /// Per-tool `filament_cost` (Orca `coFloats`, money/kg), indexed by tool id
    /// (`Extruder::filament_cost`). Drives the `; filament cost =` /
    /// `; total filament cost =` footer lines (ticket 179); empty = unauthored
    /// (canonical default `{ 0. }`), which omits both lines.
    filament_costs: Vec<f64>,
    /// G-code dialect used for flavor-specific setup commands (pressure
    /// advance, and — once packet 267 lands — the machine envelope / M413
    /// recovery). Defaults to Marlin; `run_slice`
    /// (`crates/slicer-runtime/src/run.rs`) feeds the resolved `gcode_flavor`
    /// via `with_flavor` (packet-267 design, built here for P35; 267 rebases
    /// onto this field — queue-order merge churn, not a second field).
    flavor: GcodeFlavor,
    /// `true` = relative-E mode (M83); `false` = absolute-E mode (M82).
    /// Must match the `DefaultGCodeSerializer`'s extrusion-mode setting.
    relative: bool,
    /// Resolved IMEX parallel-printing execution plan (ticket 09, P1.2).
    /// Inactive (`ImexPlan::disabled()`) for non-IMEX printers.
    imex_plan: slicer_ir::ImexPlan,
    /// Frontend compatibility profile. Legacy constructors default to Orca.
    compat_profile: CompatProfile,
    /// Retain structured layers for the optional Preview IR export.
    capture_preview: bool,
}

/// One `machine_max_*` key read by `GCode::print_machine_envelope`.
#[derive(Debug, Clone, Copy)]
enum MachineLimitKind {
    AccelerationExtruding,
    AccelerationTravel,
    AccelerationRetracting,
    AccelerationX,
    AccelerationY,
    AccelerationZ,
    AccelerationE,
    SpeedX,
    SpeedY,
    SpeedZ,
    SpeedE,
    JerkX,
    JerkY,
    JerkZ,
    JerkE,
    JunctionDeviation,
}

/// G-code `F` (mm/min) for a [`slicer_ir::TravelRetract::speed`] (mm/s).
///
/// Canonical `Extruder::retract_speed` rounds to whole mm/s (`Extruder.cpp`)
/// and `GCodeWriter` multiplies by 60 (`GCodeWriter.cpp`).
fn retract_feedrate(speed_mm_s: f32) -> f32 {
    speed_mm_s.round() * 60.0
}

/// Canonical `RetractLiftEnforceType` surface gate for Z-lift
/// (`GCode::retract`, `GCode.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetractLiftEnforce {
    /// Lift on every surface (`all_surfaces`).
    AllSurfaces,
    /// Lift only when the last non-gap extrusion role is top solid infill or
    /// ironing (`top_only`).
    TopOnly,
    /// Lift only on the bottom layer (`bottom_only`).
    BottomOnly,
    /// Lift on the bottom layer or a top surface (`top_and_bottom`).
    TopAndBottom,
}

/// Parse `retract_lift_enforce`, accepting the canonical wire spellings and
/// the canonical display labels (`All Surfaces`, `Top Only`, `Bottom Only`,
/// `Top and Bottom`). Unknown values fail closed naming the key and the four
/// legal values.
fn parse_retract_lift_enforce(raw: &str) -> Result<RetractLiftEnforce, GCodeEmitError> {
    let normalized = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match normalized.as_str() {
        "all_surfaces" => Ok(RetractLiftEnforce::AllSurfaces),
        "top_only" => Ok(RetractLiftEnforce::TopOnly),
        "bottom_only" => Ok(RetractLiftEnforce::BottomOnly),
        "top_and_bottom" => Ok(RetractLiftEnforce::TopAndBottom),
        _ => Err(GCodeEmitError::Emit(format!(
            "config key 'retract_lift_enforce': unknown value {raw:?} (expected one of: \
             all_surfaces, top_only, bottom_only, top_and_bottom)"
        ))),
    }
}

/// Canonical `ZHopType` (`PrintConfig.hpp` / `GCode::to_lift_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZHopType {
    /// `Auto Lift`: slope lead-in when the travel has XY extent, otherwise
    /// vertical lift (spiral is deferred until helical arc emission lands).
    Auto,
    /// `Normal Lift`: vertical-only lift.
    Normal,
    /// `Slope Lift`: diagonal lead-in when the travel fulfils the angle gate.
    Slope,
    /// `Spiral Lift`: parses cleanly and currently falls back to normal lift
    /// (helical arc emission is a follow-up ticket; DEV recorded at closure).
    Spiral,
}

/// Parse `z_hop_types`, accepting the canonical wire keys (`auto`, `normal`,
/// `slope`, `spiral`) and the canonical display spellings (`Auto Lift`,
/// `Normal Lift`, `Slope Lift`, `Spiral Lift`). Unknown values fail closed
/// naming the key and the four legal values.
fn parse_z_hop_type(raw: &str) -> Result<ZHopType, GCodeEmitError> {
    let normalized = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match normalized.as_str() {
        "auto" | "auto_lift" => Ok(ZHopType::Auto),
        "normal" | "normal_lift" => Ok(ZHopType::Normal),
        "slope" | "slope_lift" => Ok(ZHopType::Slope),
        "spiral" | "spiral_lift" => Ok(ZHopType::Spiral),
        _ => Err(GCodeEmitError::Emit(format!(
            "config key 'z_hop_types': unknown value {raw:?} (expected one of: \
             auto, normal, slope, spiral)"
        ))),
    }
}

/// Tolerance used by the wipe retraction split (canonical `EPSILON`).
const WIPE_EPSILON: f32 = 1e-6;

/// Canonical `Wipe::RetractionValues` (`GCode.cpp`): the three-part retract
/// split around a wipe move.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WipeRetractionLengths {
    before_wipe: f32,
    during_wipe: f32,
    after_wipe: f32,
}

/// Canonical `Wipe::calculateWipeRetractionLengths` (`GCode.cpp`) arithmetic:
/// `Extruder::retract_before_wipe` / `Extruder::retract_after_wipe` percent
/// clamping, the `max(wipe_speed, 10.0)` mm/s floor, the during-wipe cap
/// `retract_speed * wipe_path_len / wipe_speed`, and excess rolled into the
/// pre-wipe length.
fn calculate_wipe_retraction_lengths(
    retraction_length: f32,
    retract_before_wipe_percent: f32,
    retract_after_wipe_percent: f32,
    retract_speed_mm_s: f32,
    wipe_path_len: f32,
    wipe_speed_mm_s: f32,
) -> WipeRetractionLengths {
    let before_factor = (retract_before_wipe_percent * 0.01).clamp(0.0, 1.0);
    let after_factor = (retract_after_wipe_percent * 0.01)
        .clamp(0.0, 1.0)
        .min(1.0 - before_factor);
    if retraction_length <= WIPE_EPSILON {
        return WipeRetractionLengths {
            before_wipe: 0.0,
            during_wipe: 0.0,
            after_wipe: 0.0,
        };
    }
    let mut before_wipe = retraction_length * before_factor;
    let after_wipe = retraction_length * after_factor;
    let remaining = retraction_length - before_wipe - after_wipe;
    if remaining <= WIPE_EPSILON {
        return WipeRetractionLengths {
            before_wipe,
            during_wipe: 0.0,
            after_wipe,
        };
    }
    let wipe_speed_mm_s = wipe_speed_mm_s.max(10.0);
    let during_cap = retract_speed_mm_s * wipe_path_len / wipe_speed_mm_s;
    if during_cap <= WIPE_EPSILON {
        return WipeRetractionLengths {
            before_wipe,
            during_wipe: 0.0,
            after_wipe,
        };
    }
    if during_cap >= remaining {
        return WipeRetractionLengths {
            before_wipe,
            during_wipe: remaining,
            after_wipe,
        };
    }
    before_wipe += remaining - during_cap;
    WipeRetractionLengths {
        before_wipe,
        during_wipe: during_cap,
        after_wipe,
    }
}

/// Reverse-retrace destinations over `points` (forward extrusion order) up to
/// `wipe_distance` mm. Returns the polyline vertices after the current point;
/// each successive vertex is one wipe `Move` destination.
fn build_wipe_retrace(points: &[(f32, f32)], wipe_distance: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    if points.len() < 2 || wipe_distance <= WIPE_EPSILON {
        return out;
    }
    let mut remaining = wipe_distance;
    let mut cursor = points[points.len() - 1];
    for pair in points.windows(2).rev() {
        let (ax, ay) = pair[0];
        let (bx, by) = pair[1];
        let seg_dx = bx - ax;
        let seg_dy = by - ay;
        let seg_len = (seg_dx * seg_dx + seg_dy * seg_dy).sqrt();
        if seg_len <= WIPE_EPSILON {
            continue;
        }
        let avail = ((cursor.0 - ax).powi(2) + (cursor.1 - ay).powi(2))
            .sqrt()
            .min(seg_len);
        if avail <= WIPE_EPSILON {
            continue;
        }
        if avail <= remaining + WIPE_EPSILON {
            out.push((ax, ay));
            remaining -= avail;
            cursor = (ax, ay);
            if remaining <= WIPE_EPSILON {
                break;
            }
        } else {
            let ux = (ax - cursor.0) / avail;
            let uy = (ay - cursor.1) / avail;
            out.push((cursor.0 + ux * remaining, cursor.1 + uy * remaining));
            break;
        }
    }
    out
}

/// XY length of an entity's attached `travel_moves` starting from the entity's
/// last emitted XY point (`GCode::needs_retraction` travel-length gate).
/// `None` when `start` is undefined or there are no attached travels.
fn attached_travel_xy_length(start: (f32, f32), travels: &[&TravelMove]) -> f32 {
    let mut current = start;
    let mut total = 0.0_f32;
    for tm in travels {
        let mut next = current;
        if let Some(x) = tm.x {
            next.0 = x;
        }
        if let Some(y) = tm.y {
            next.1 = y;
        }
        let dx = next.0 - current.0;
        let dy = next.1 - current.1;
        total += (dx * dx + dy * dy).sqrt();
        current = next;
    }
    total
}

/// XY polyline length of a sequence of model-space points.
fn polyline_xy_length(points: &[(f32, f32)]) -> f32 {
    points
        .windows(2)
        .map(|pair| {
            let dx = pair[1].0 - pair[0].0;
            let dy = pair[1].1 - pair[0].1;
            (dx * dx + dy * dy).sqrt()
        })
        .sum()
}

impl DefaultGCodeEmitter {
    /// Creates a new `DefaultGCodeEmitter` with the given slicer version.
    ///
    /// Defaults to relative-E mode (M83) to match `DefaultGCodeSerializer::new()`.
    pub fn new(slicer_version: String) -> Self {
        Self {
            slicer_version,
            feedrate_config: FeedrateConfig::default(),
            gcode_xy_decimals: 3,
            resolved_config: ResolvedConfig::default(),
            tool_configs: std::collections::BTreeMap::new(),
            extruder_configs: BTreeMap::new(),
            filament_map: Vec::new(),
            filament_costs: Vec::new(),
            flavor: GcodeFlavor::Marlin,
            relative: true,
            imex_plan: slicer_ir::ImexPlan::disabled(),
            compat_profile: CompatProfile::Orca,
            capture_preview: false,
        }
    }

    /// Creates a new `DefaultGCodeEmitter` with explicit configuration.
    pub fn new_with_config(slicer_version: String, feedrate_config: FeedrateConfig) -> Self {
        Self {
            slicer_version,
            feedrate_config,
            gcode_xy_decimals: 3,
            resolved_config: ResolvedConfig::default(),
            tool_configs: std::collections::BTreeMap::new(),
            extruder_configs: BTreeMap::new(),
            filament_map: Vec::new(),
            filament_costs: Vec::new(),
            flavor: GcodeFlavor::Marlin,
            relative: true,
            imex_plan: slicer_ir::ImexPlan::disabled(),
            compat_profile: CompatProfile::Orca,
            capture_preview: false,
        }
    }

    /// Select the frontend compatibility profile used for role markers.
    #[must_use]
    pub fn with_compat_profile(mut self, profile: CompatProfile) -> Self {
        self.compat_profile = profile;
        self
    }

    /// Enable or disable structured layer capture for Preview IR.
    #[must_use]
    pub fn with_preview_capture(mut self, enabled: bool) -> Self {
        self.capture_preview = enabled;
        self
    }

    /// Attaches a resolved IMEX parallel-printing plan (ticket 09, P1.2).
    pub fn with_imex_plan(mut self, plan: slicer_ir::ImexPlan) -> Self {
        self.imex_plan = plan;
        self
    }

    /// Attaches per-tool/extruder config overlays (`tool_config:<idx>:<key>`),
    /// keyed by `tool_index`. Applied at emit time for tool-resolvable settings.
    pub fn with_tool_configs(
        mut self,
        tool_configs: std::collections::BTreeMap<u32, ResolvedConfig>,
    ) -> Self {
        self.tool_configs = tool_configs;
        self
    }

    /// Attaches the whole-list `filament_cost` values (canonical `coFloats`,
    /// money/kg) read at the export seam. Empty keeps the cost footer lines
    /// omitted (the unauthored default).
    pub fn with_filament_costs(mut self, filament_costs: Vec<f64>) -> Self {
        self.filament_costs = filament_costs;
        self
    }

    /// Attaches per-extruder resolved configs keyed by physical extruder index
    /// (ADR-0075). Supplies the per-extruder `extruder_offset` read at emit
    /// time.
    pub fn with_extruder_configs(
        mut self,
        extruder_configs: BTreeMap<u32, ResolvedConfig>,
    ) -> Self {
        self.extruder_configs = extruder_configs;
        self
    }

    /// Attaches the tool -> extruder map (`filament_map`, ADR-0075).
    pub fn with_filament_map(mut self, filament_map: Vec<u32>) -> Self {
        self.filament_map = filament_map;
        self
    }

    /// Maps a logical tool index to its physical extruder via `filament_map`
    /// (ADR-0075). An absent map entry falls back to extruder 0.
    fn extruder_for_tool(&self, tool: u32) -> u32 {
        self.filament_map.get(tool as usize).copied().unwrap_or(0)
    }

    /// Resolves the active XY offset for `tool`: `tool` -> mapped extruder from
    /// `filament_map` (falling back to extruder 0) -> that extruder's
    /// `extruder_offset` extension (falling back to `resolved_config`) ->
    /// canonical `"XxY"` point parse. Absent or default `"0x0"` is `(0, 0)`.
    fn extruder_offset_for_tool(&self, tool: u32) -> (f32, f32) {
        let extruder = self.extruder_for_tool(tool);
        let value = self
            .extruder_configs
            .get(&extruder)
            .and_then(|config| config.extensions.get("extruder_offset"))
            .or_else(|| self.resolved_config.extensions.get("extruder_offset"));
        let Some(ConfigValue::String(text)) = value else {
            return (0.0, 0.0);
        };
        slicer_ir::parse_orca_point_string(text)
            .map(|(x, y)| (x as f32, y as f32))
            .unwrap_or((0.0, 0.0))
    }

    /// Read one `machine_max_*` limit pair from a resolved config. Existing
    /// pairs are typed fields; packet 27's new keys read through the validated
    /// `ResolvedConfig` accessors.
    fn read_machine_limit_pair(
        cfg: &ResolvedConfig,
        kind: MachineLimitKind,
    ) -> Result<Option<MachineLimitPair>, GCodeEmitError> {
        match kind {
            MachineLimitKind::AccelerationExtruding => Ok(cfg.machine_max_acceleration_extruding),
            MachineLimitKind::AccelerationTravel => Ok(cfg.machine_max_acceleration_travel),
            MachineLimitKind::AccelerationRetracting => cfg
                .machine_max_acceleration_retracting()
                .map_err(GCodeEmitError::Config),
            MachineLimitKind::AccelerationX => cfg
                .machine_max_acceleration_x()
                .map_err(GCodeEmitError::Config),
            MachineLimitKind::AccelerationY => cfg
                .machine_max_acceleration_y()
                .map_err(GCodeEmitError::Config),
            MachineLimitKind::AccelerationZ => cfg
                .machine_max_acceleration_z()
                .map_err(GCodeEmitError::Config),
            MachineLimitKind::AccelerationE => cfg
                .machine_max_acceleration_e()
                .map_err(GCodeEmitError::Config),
            MachineLimitKind::SpeedX => Ok(cfg.machine_max_speed_x),
            MachineLimitKind::SpeedY => Ok(cfg.machine_max_speed_y),
            MachineLimitKind::SpeedZ => Ok(cfg.machine_max_speed_z),
            MachineLimitKind::SpeedE => Ok(cfg.machine_max_speed_e),
            MachineLimitKind::JerkX => Ok(cfg.machine_max_jerk_x),
            MachineLimitKind::JerkY => Ok(cfg.machine_max_jerk_y),
            MachineLimitKind::JerkZ => Ok(cfg.machine_max_jerk_z),
            MachineLimitKind::JerkE => Ok(cfg.machine_max_jerk_e),
            MachineLimitKind::JunctionDeviation => cfg
                .machine_max_junction_deviation()
                .map_err(GCodeEmitError::Config),
        }
    }

    /// Canonical `print_machine_envelope`'s `MAX_LIMIT(OPT)`: the maximum of
    /// `pair.normal` across the used physical extruders. Each extruder reads
    /// its own `extruder_configs` entry and falls back to `resolved_config`
    /// when that entry (or the key inside it) has no override. `.stealth` is
    /// never read by the envelope. Returns `None` when no used extruder
    /// carries the limit (absent-pair omission keeps bare defaults silent).
    fn machine_limit_max_normal(
        &self,
        used_extruders: &BTreeSet<u32>,
        kind: MachineLimitKind,
    ) -> Result<Option<f32>, GCodeEmitError> {
        let mut maximum: Option<f32> = None;
        for &extruder in used_extruders {
            let scoped = match self.extruder_configs.get(&extruder) {
                Some(cfg) => Self::read_machine_limit_pair(cfg, kind)?,
                None => None,
            };
            let pair = match scoped {
                Some(pair) => Some(pair),
                None => Self::read_machine_limit_pair(&self.resolved_config, kind)?,
            };
            if let Some(pair) = pair {
                maximum = Some(maximum.map_or(pair.normal, |current| current.max(pair.normal)));
            }
        }
        Ok(maximum)
    }

    /// Physical extruder ids used by this print (canonical
    /// `GCode::print_machine_envelope`'s `m_writer.extruders()` loop). Under an
    /// active IMEX plan every active physical head participates; otherwise the
    /// tool index of every emitted entity maps through `filament_map`
    /// (defaulting to `{0}` when the print has no entities).
    fn used_physical_extruders(&self, layer_irs: &[LayerCollectionIR]) -> BTreeSet<u32> {
        if self.imex_plan.active {
            let mut used = self.imex_plan.active_physical_tools.clone();
            used.insert(self.imex_plan.primary_tool);
            for head in &self.imex_plan.secondary_heads {
                used.insert(head.physical_tool);
            }
            if used.is_empty() {
                used.insert(0);
            }
            return used;
        }
        let mut used = BTreeSet::new();
        for layer in layer_irs {
            for entity in &layer.ordered_entities {
                used.insert(self.extruder_for_tool(entity.tool_index));
            }
        }
        if used.is_empty() {
            used.insert(0);
        }
        used
    }

    /// Canonical `GCode::print_machine_envelope` (`GCode.cpp`) and
    /// `GCodeWriter::set_junction_deviation` / `set_input_shaping`:
    /// `M201` / `M203` / `M204` / `M205` (or `M566`) / `M205 J` / `M593` in
    /// canonical order. Outer gate: `emit_machine_limits_to_gcode` and flavor
    /// Marlin, Marlin2, or RepRapFirmware. Each line is emitted only when all
    /// axes it requires are configured.
    fn build_machine_envelope_commands(
        &self,
        used_extruders: &BTreeSet<u32>,
    ) -> Result<Vec<GCodeCommand>, GCodeEmitError> {
        let mut commands = Vec::new();
        if !self
            .resolved_config
            .emit_machine_limits_to_gcode()
            .map_err(GCodeEmitError::Config)?
        {
            return Ok(commands);
        }
        if !matches!(
            self.flavor,
            GcodeFlavor::Marlin | GcodeFlavor::Marlin2 | GcodeFlavor::RepRapFirmware
        ) {
            return Ok(commands);
        }
        // Canonical `print_machine_envelope` receives no empty set: a print with
        // no emitted entities still defaults to extruder 0.
        let used = if used_extruders.is_empty() {
            BTreeSet::from([0u32])
        } else {
            used_extruders.clone()
        };
        let round_non_negative = |value: f32| (f64::from(value) + 0.5) as i64;
        let factor: f64 = if matches!(self.flavor, GcodeFlavor::RepRapFirmware) {
            60.0
        } else {
            1.0
        };
        let round_scaled = |value: f32| (f64::from(value) * factor + 0.5) as i64;

        // M201: maximum acceleration for X/Y/Z/E (unscaled for every flavor).
        let accel_x = self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationX)?;
        let accel_y = self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationY)?;
        let accel_z = self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationZ)?;
        let accel_e = self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationE)?;
        if let (Some(x), Some(y), Some(z), Some(e)) = (accel_x, accel_y, accel_z, accel_e) {
            commands.push(GCodeCommand::Raw {
                text: format!(
                    "M201 X{} Y{} Z{} E{}",
                    round_non_negative(x),
                    round_non_negative(y),
                    round_non_negative(z),
                    round_non_negative(e)
                ),
            });
        }

        // M203: maximum feedrates (RRF multiplies by 60 to mm/min).
        let speed_x = self.machine_limit_max_normal(&used, MachineLimitKind::SpeedX)?;
        let speed_y = self.machine_limit_max_normal(&used, MachineLimitKind::SpeedY)?;
        let speed_z = self.machine_limit_max_normal(&used, MachineLimitKind::SpeedZ)?;
        let speed_e = self.machine_limit_max_normal(&used, MachineLimitKind::SpeedE)?;
        if let (Some(x), Some(y), Some(z), Some(e)) = (speed_x, speed_y, speed_z, speed_e) {
            commands.push(GCodeCommand::Raw {
                text: format!(
                    "M203 X{} Y{} Z{} E{}",
                    round_scaled(x),
                    round_scaled(y),
                    round_scaled(z),
                    round_scaled(e)
                ),
            });
        }

        // M204: print / retract / travel acceleration. Legacy Marlin reports
        // the extruding acceleration as travel too; Marlin2 adds `R`; RRF has
        // no `R` parameter and no trailing comment on legacy Marlin.
        let accel_extruding =
            self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationExtruding)?;
        let accel_travel =
            self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationTravel)?;
        let accel_retracting =
            self.machine_limit_max_normal(&used, MachineLimitKind::AccelerationRetracting)?;
        match self.flavor {
            GcodeFlavor::RepRapFirmware => {
                if let (Some(extruding), Some(travel)) = (accel_extruding, accel_travel) {
                    commands.push(GCodeCommand::Raw {
                        text: format!(
                            "M204 P{} T{} ; sets acceleration (P, T), mm/sec^2",
                            round_non_negative(extruding),
                            round_non_negative(travel)
                        ),
                    });
                }
            }
            GcodeFlavor::Marlin2 => {
                if let (Some(extruding), Some(retracting), Some(travel)) =
                    (accel_extruding, accel_retracting, accel_travel)
                {
                    commands.push(GCodeCommand::Raw {
                        text: format!(
                            "M204 P{} R{} T{} ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2",
                            round_non_negative(extruding),
                            round_non_negative(retracting),
                            round_non_negative(travel)
                        ),
                    });
                }
            }
            GcodeFlavor::Marlin => {
                if let (Some(extruding), Some(retracting)) = (accel_extruding, accel_retracting) {
                    commands.push(GCodeCommand::Raw {
                        text: format!(
                            "M204 P{} R{} T{}",
                            round_non_negative(extruding),
                            round_non_negative(retracting),
                            round_non_negative(extruding)
                        ),
                    });
                }
            }
            GcodeFlavor::Klipper | GcodeFlavor::Repetier => {}
        }

        // M205 (Marlin) / M566 (RRF): jerk limits.
        let jerk_x = self.machine_limit_max_normal(&used, MachineLimitKind::JerkX)?;
        let jerk_y = self.machine_limit_max_normal(&used, MachineLimitKind::JerkY)?;
        let jerk_z = self.machine_limit_max_normal(&used, MachineLimitKind::JerkZ)?;
        let jerk_e = self.machine_limit_max_normal(&used, MachineLimitKind::JerkE)?;
        if let (Some(x), Some(y), Some(z), Some(e)) = (jerk_x, jerk_y, jerk_z, jerk_e) {
            let sx = f64::from(x) * factor;
            let sy = f64::from(y) * factor;
            let sz = f64::from(z) * factor;
            let se = f64::from(e) * factor;
            let text = if matches!(self.flavor, GcodeFlavor::RepRapFirmware) {
                format!("M566 X{sx:.2} Y{sy:.2} Z{sz:.2} E{se:.2} ; sets the jerk limits, mm/min")
            } else {
                format!("M205 X{sx:.2} Y{sy:.2} Z{sz:.2} E{se:.2} ; sets the jerk limits, mm/sec")
            };
            commands.push(GCodeCommand::Raw { text });
        }

        // M205 J (via the single-owner flavor helper): Marlin2 only, clamped to
        // the same maximum limit canonical passes as both value and cap.
        if let Some(junction_deviation) =
            self.machine_limit_max_normal(&used, MachineLimitKind::JunctionDeviation)?
        {
            if let Some(text) = self
                .flavor
                .set_junction_deviation(junction_deviation, junction_deviation)
            {
                commands.push(GCodeCommand::Raw {
                    text: text.trim_end_matches(['\n', '\r']).to_string(),
                });
            }
        }

        // M593 input shaping (inner gate: emit && flavor != Marlin legacy;
        // outer gate already limits this to Marlin2 / RRF).
        if matches!(
            self.flavor,
            GcodeFlavor::Marlin2 | GcodeFlavor::RepRapFirmware | GcodeFlavor::Klipper
        ) {
            let shaping = self
                .resolved_config
                .input_shaping_config()
                .map_err(GCodeEmitError::Config)?;
            if shaping.emit {
                let x_shaper_type = if shaping.shaper_type == "Disable" {
                    "Disable"
                } else {
                    shaping.shaper_type.as_str()
                };
                if let Some(text) = self
                    .flavor
                    .set_input_shaping('X', shaping.damp_x, shaping.freq_x, x_shaper_type)
                    .map_err(GCodeEmitError::Config)?
                {
                    commands.push(GCodeCommand::Raw {
                        text: text.trim_end_matches(['\n', '\r']).to_string(),
                    });
                }
                if !matches!(self.flavor, GcodeFlavor::RepRapFirmware)
                    && shaping.shaper_type != "Disable"
                {
                    if let Some(text) = self
                        .flavor
                        .set_input_shaping('Y', shaping.damp_y, shaping.freq_y, "")
                        .map_err(GCodeEmitError::Config)?
                    {
                        commands.push(GCodeCommand::Raw {
                            text: text.trim_end_matches(['\n', '\r']).to_string(),
                        });
                    }
                }
            }
        }

        Ok(commands)
    }

    /// Emit the canonical wipe-tower continuity move after a `ToolChange` whose
    /// active XY offset changes, keeping the nozzle at the same model-space XY
    /// in the new offset frame (`WipeTowerIntegration::post_process_wipe_tower_moves`).
    fn push_toolchange_continuity_move(
        &self,
        from_tool: u32,
        to_tool: u32,
        last_unshifted_xy: Option<(f32, f32)>,
        layer_index: u32,
        commands: &mut Vec<GCodeCommand>,
        state: &mut EmitState,
    ) {
        let old_offset = self.extruder_offset_for_tool(from_tool);
        let new_offset = self.extruder_offset_for_tool(to_tool);
        if old_offset == new_offset {
            return;
        }
        let Some((lx, ly)) = last_unshifted_xy else {
            return;
        };
        self.emit_travel_acceleration(layer_index, commands, state);
        commands.push(GCodeCommand::Move {
            x: Some(lx - new_offset.0),
            y: Some(ly - new_offset.1),
            z: None,
            e: None,
            f: self.travel_feedrate_for_layer_mm_per_min(layer_index),
            role: ExtrusionRole::Custom("Travel".to_string()),
        });
    }

    /// Resolves the retraction length for `tool`: the per-tool override when a
    /// `tool_config:<tool>:retract_length` was set, else the global value.
    ///
    /// Retained for wipe-tower compatibility and the in-file regression tests;
    /// toolchange synthesis sites read
    /// [`Self::retract_length_toolchange_for_tool`] instead.
    #[allow(dead_code)]
    fn retract_length_for_tool(&self, tool: u32) -> f32 {
        self.tool_configs
            .get(&tool)
            .map(|c| c.retract_length)
            .unwrap_or(self.resolved_config.retract_length)
    }

    /// Resolved [`JerkConfig`] and the positive `.normal` X/Y jerk limits for
    /// the active tool's physical extruder (`extruder_configs`, falling back
    /// to `resolved_config`).
    fn jerk_motion_for_tool(&self, tool: u32) -> Result<(JerkConfig, f32, f32), GCodeEmitError> {
        let extruder = self.extruder_for_tool(tool);
        let cfg = self
            .extruder_configs
            .get(&extruder)
            .unwrap_or(&self.resolved_config);
        let jerk = cfg.jerk_config().map_err(GCodeEmitError::Config)?;
        Ok((
            jerk,
            cfg.machine_max_jerk_x.map_or(0.0, |pair| pair.normal),
            cfg.machine_max_jerk_y.map_or(0.0, |pair| pair.normal),
        ))
    }

    /// Emit one print/travel XY jerk change through the shared writer state.
    /// Klipper goes through the combined `set_accel_and_jerk` helper (with
    /// acceleration `0` until the acceleration emitter lands); every other
    /// flavor goes through `set_jerk_xy`.
    fn emit_jerk_change(
        &self,
        jerk: f32,
        max_jerk_x: f32,
        max_jerk_y: f32,
        state: &mut EmitState,
        commands: &mut Vec<GCodeCommand>,
    ) {
        let command = if matches!(self.flavor, GcodeFlavor::Klipper) {
            let mut clamped = jerk;
            if max_jerk_x > 0.0 && clamped > max_jerk_x {
                clamped = max_jerk_x;
            }
            if max_jerk_y > 0.0 && clamped > max_jerk_y {
                clamped = max_jerk_y;
            }
            self.flavor.set_accel_and_jerk(
                0,
                clamped,
                None,
                &mut state.last_accel,
                &mut state.last_jerk,
            )
        } else {
            self.flavor
                .set_jerk_xy(jerk, max_jerk_x, max_jerk_y, &mut state.last_jerk)
        };
        if let Some(text) = command {
            commands.push(GCodeCommand::Raw {
                text: text.trim_end_matches(['\n', '\r']).to_string(),
            });
        }
    }

    /// Resolves a `path-optimization-default` config key for `tool`: the
    /// per-tool overlay's `extensions[key]`, else the global
    /// `resolved_config.extensions[key]`, else `default`.
    ///
    /// Only [`ConfigValue::Float`] is read in each bucket, mirroring
    /// `path-optimization-default`'s `Module::from_config` (a non-float entry
    /// falls through to the next source rather than being coerced). The
    /// per-tool values reach `tool_configs` from `run_slice_shared`'s
    /// `per_tool_configs_map` (`crates/slicer-runtime/src/run.rs`,
    /// `ConfigScope::Tool`); the global `extensions` carrier is the same one
    /// the emitter's `flush_into_*` read uses.
    fn tool_extension_f32(&self, tool: u32, key: &str, default: f32) -> f32 {
        fn numeric(value: &ConfigValue) -> Option<f32> {
            match value {
                ConfigValue::Float(value) => Some(*value as f32),
                ConfigValue::Int(value) => Some(*value as f32),
                _ => None,
            }
        }
        let per_tool = self
            .tool_configs
            .get(&tool)
            .and_then(|config| config.extensions.get(key))
            .and_then(numeric);
        per_tool.unwrap_or_else(|| {
            self.resolved_config
                .extensions
                .get(key)
                .and_then(numeric)
                .unwrap_or(default)
        })
    }

    /// Resolves a boolean config key for `tool`: the per-tool overlay's
    /// `extensions[key]`, else the global `resolved_config.extensions[key]`,
    /// else `default`.
    ///
    /// Completes the per-tool extension helper trio beside
    /// [`Self::tool_extension_f32`] / [`Self::tool_extension_str`].
    fn tool_extension_bool(&self, tool: u32, key: &str, default: bool) -> bool {
        fn boolean(value: &ConfigValue) -> Option<bool> {
            match value {
                ConfigValue::Bool(value) => Some(*value),
                ConfigValue::Int(0) => Some(false),
                ConfigValue::Int(1) => Some(true),
                ConfigValue::String(text) => match text.trim() {
                    "true" | "1" => Some(true),
                    "false" | "0" => Some(false),
                    _ => None,
                },
                _ => None,
            }
        }
        let per_tool = self
            .tool_configs
            .get(&tool)
            .and_then(|config| config.extensions.get(key))
            .and_then(boolean);
        per_tool.unwrap_or_else(|| {
            self.resolved_config
                .extensions
                .get(key)
                .and_then(boolean)
                .unwrap_or(default)
        })
    }

    /// Resolves a string config key for `tool`: the per-tool overlay's
    /// `extensions[key]`, else the global `resolved_config.extensions[key]`,
    /// else `default`.
    fn tool_extension_str(&self, tool: u32, key: &str, default: &str) -> String {
        let per_tool = self
            .tool_configs
            .get(&tool)
            .and_then(|config| config.extensions.get(key))
            .and_then(|value| match value {
                ConfigValue::String(text) => Some(text.clone()),
                _ => None,
            });
        per_tool.unwrap_or_else(|| match self.resolved_config.extensions.get(key) {
            Some(ConfigValue::String(text)) => text.clone(),
            _ => default.to_string(),
        })
    }

    /// Resolves a percent-magnitude config key for `tool`: the per-tool
    /// overlay's `extensions[key]`, else the global `resolved_config.extensions`
    /// entry, else `default`. Reads canonical `ConfigValue::Percent` as well as
    /// raw `Float` / `Int` magnitudes.
    fn tool_extension_percent(&self, tool: u32, key: &str, default: f32) -> f32 {
        fn percent(value: &ConfigValue) -> Option<f32> {
            match value {
                ConfigValue::Percent(value) => Some(*value as f32),
                ConfigValue::Float(value) => Some(*value as f32),
                ConfigValue::Int(value) => Some(*value as f32),
                ConfigValue::FloatOrPercent { value, .. } => Some(*value as f32),
                _ => None,
            }
        }
        let per_tool = self
            .tool_configs
            .get(&tool)
            .and_then(|config| config.extensions.get(key))
            .and_then(percent);
        per_tool.unwrap_or_else(|| {
            self.resolved_config
                .extensions
                .get(key)
                .and_then(percent)
                .unwrap_or(default)
        })
    }

    /// Resolves an integer config key for `tool`: the per-tool overlay's
    /// `extensions[key]`, else the global `resolved_config.extensions[key]`,
    /// or `None` when neither bucket carries an `Int` value.
    ///
    /// Mirrors [`Self::tool_extension_f32`] for the per-filament thermal keys
    /// read by canonical `GCode::process_layer`'s first-to-second-layer
    /// transition (`nozzle_temperature` / `nozzle_temperature_initial_layer`)
    /// and bed-temperature selection (`*_plate_temp[_initial_layer]`).
    fn tool_extension_i64(&self, tool: u32, key: &str) -> Option<i64> {
        let per_tool =
            self.tool_configs
                .get(&tool)
                .and_then(|config| match config.extensions.get(key) {
                    Some(ConfigValue::Int(value)) => Some(*value),
                    _ => None,
                });
        per_tool.or_else(|| match self.resolved_config.extensions.get(key) {
            Some(ConfigValue::Int(value)) => Some(*value),
            _ => None,
        })
    }

    /// Resolves a print-scoped integer config key from the global
    /// `resolved_config.extensions`, falling back to `default`.
    fn global_extension_i64(&self, key: &str, default: i64) -> i64 {
        match self.resolved_config.extensions.get(key) {
            Some(ConfigValue::Int(value)) => *value,
            _ => default,
        }
    }

    /// Resolves a print-scoped floating-point config key from the global
    /// `resolved_config.extensions`, accepting an integer spelling too and
    /// falling back to `default`.
    fn global_extension_f64(&self, key: &str, default: f64) -> f64 {
        match self.resolved_config.extensions.get(key) {
            Some(ConfigValue::Float(value)) => *value,
            Some(ConfigValue::Int(value)) => *value as f64,
            _ => default,
        }
    }

    /// Resolved P42 ooze-prevention / preheat settings with canonical defaults.
    fn ooze_settings(&self) -> crate::ooze::OozeSettings {
        crate::ooze::OozeSettings {
            enabled: self.extension_bool("ooze_prevention", false),
            standby_temperature_delta: self.global_extension_i64("standby_temperature_delta", -5),
            preheat_time: self.global_extension_f64("preheat_time", 30.0),
            preheat_steps: self.global_extension_i64("preheat_steps", 1),
        }
    }

    /// Active nozzle temperature for `tool` (canonical `OozePrevention::_get_temp`).
    fn active_nozzle_temp_for(&self, tool: u32, on_first_layer: bool) -> Option<i64> {
        crate::ooze::active_nozzle_temp(
            on_first_layer,
            self.tool_extension_i64(tool, "nozzle_temperature"),
            self.tool_extension_i64(tool, "nozzle_temperature_initial_layer"),
        )
    }

    /// Canonical bed-temperature selector (`GCode::get_highest_bed_temperature`
    /// and `GCode::get_bed_temperature`, `GCode.cpp`).
    ///
    /// Returns `None` when `curr_bed_type` is absent (or not a canonical plate),
    /// keeping bare `DefaultGCodeEmitter::new(...)` tests silent. Reads the
    /// active plate's initial-layer or other-layers vector key per `first_layer`
    /// and delegates the formula to [`slicer_ir::bed_temp::select_bed_temperature`].
    fn resolve_bed_temperature(
        &self,
        first_layer: bool,
        used_tools: &std::collections::BTreeSet<u32>,
        first_extruder_id: u32,
    ) -> Option<i64> {
        let bed_type = match self.resolved_config.extensions.get("curr_bed_type") {
            Some(ConfigValue::String(name)) => {
                slicer_ir::bed_temp::BedType::parse_config_str(name)?
            }
            _ => return None,
        };
        let formula = match self
            .resolved_config
            .extensions
            .get("bed_temperature_formula")
        {
            Some(ConfigValue::String(name)) => {
                slicer_ir::bed_temp::BedTempFormula::parse_config_str(name)
                    .unwrap_or(slicer_ir::bed_temp::BedTempFormula::HighestTemp)
            }
            _ => slicer_ir::bed_temp::BedTempFormula::HighestTemp,
        };
        let key = if first_layer {
            bed_type.initial_layer_temp_key()
        } else {
            bed_type.temp_key()
        };
        slicer_ir::bed_temp::select_bed_temperature(
            formula,
            used_tools.iter().copied(),
            first_extruder_id,
            |tool| self.tool_extension_i64(tool, key),
        )
    }

    /// Read a boolean key from `resolved_config.extensions` (module-owned
    /// carrier), accepting canonical CLI spellings.
    fn extension_bool(&self, key: &str, default: bool) -> bool {
        match self.resolved_config.extensions.get(key) {
            Some(ConfigValue::Bool(value)) => *value,
            Some(ConfigValue::Int(value)) => *value != 0,
            Some(ConfigValue::String(text)) => match text.trim() {
                "true" | "1" | "yes" => true,
                "false" | "0" | "no" => false,
                _ => default,
            },
            _ => default,
        }
    }

    /// Read a float key from `resolved_config.extensions`.
    fn extension_f32(&self, key: &str, default: f32) -> f32 {
        match self.resolved_config.extensions.get(key) {
            Some(ConfigValue::Float(value)) => *value as f32,
            Some(ConfigValue::Int(value)) => *value as f32,
            Some(ConfigValue::String(text)) => text.trim().parse::<f32>().unwrap_or(default),
            _ => default,
        }
    }

    /// Per-extruder resolved config for `tool` (falling back to the print-wide
    /// `resolved_config` when the extruder has no overlay, matching
    /// `GCodeWriter::set_extruder` reading the active filament's extruder).
    fn config_for_tool(&self, tool: u32) -> &ResolvedConfig {
        let extruder = self.extruder_for_tool(tool);
        self.extruder_configs
            .get(&extruder)
            .unwrap_or(&self.resolved_config)
    }

    /// Read an absolute acceleration key for `cfg`, falling back to the
    /// print-wide `resolved_config.extensions` entry. `float_or_percent`
    /// values are expected to have been expanded by
    /// `expand_automatic_values` (`is_percent == false`); an unexpanded
    /// percent value contributes nothing.
    fn accel_extension(&self, cfg: &ResolvedConfig, key: &str) -> f64 {
        let value = cfg
            .extensions
            .get(key)
            .or_else(|| self.resolved_config.extensions.get(key));
        match value {
            Some(ConfigValue::Float(value)) => *value,
            Some(ConfigValue::Int(value)) => *value as f64,
            Some(ConfigValue::FloatOrPercent {
                value,
                is_percent: false,
            }) => *value,
            _ => 0.0,
        }
    }

    /// Klipper `accel_to_decel_factor` (`Some(factor)` when enabled, `None`
    /// when disabled). Canonical defaults: enabled, 50%.
    fn klipper_accel_to_decel_factor(&self) -> Option<u32> {
        if !self.extension_bool("accel_to_decel_enable", true) {
            return None;
        }
        let factor = match self.resolved_config.extensions.get("accel_to_decel_factor") {
            Some(ConfigValue::Percent(value)) => *value,
            Some(ConfigValue::Float(value)) => *value,
            Some(ConfigValue::Int(value)) => *value as f64,
            Some(ConfigValue::FloatOrPercent { value, .. }) => *value,
            _ => 50.0,
        };
        Some(factor.max(0.0).round() as u32)
    }

    /// Clamp `accel` to a machine-max `.normal` limit converted the canonical
    /// way (`std::round` then unsigned integer), when the limit is configured
    /// and positive (`GCodeWriter::set_acceleration_internal`).
    fn clamp_to_machine_max(
        accel: u32,
        limit: Option<slicer_ir::resolved_config::MachineLimitPair>,
    ) -> u32 {
        match limit {
            Some(pair) if pair.normal > 0.0 && pair.normal.is_finite() => {
                let max = pair.normal.round() as u32;
                accel.min(max)
            }
            _ => accel,
        }
    }

    /// Canonical `GCode::_extrude` acceleration selection for one print entity
    /// (pure per-entity, no restore state). Returns 0 when the master gate
    /// `default_acceleration > 0` fails.
    fn print_acceleration_for(
        &self,
        cfg: &ResolvedConfig,
        layer_index: u32,
        role: &ExtrusionRole,
        _points: &[slicer_ir::Point3WithWidth],
    ) -> u32 {
        let default_acceleration = self.accel_extension(cfg, "default_acceleration");
        if default_acceleration <= 0.0 {
            return 0;
        }
        let initial_layer = self.accel_extension(cfg, "initial_layer_acceleration");
        let bridge = self.accel_extension(cfg, "bridge_acceleration");
        let sparse = self.accel_extension(cfg, "sparse_infill_acceleration");
        let internal_solid = self.accel_extension(cfg, "internal_solid_infill_acceleration");
        let outer_wall = self.accel_extension(cfg, "outer_wall_acceleration");
        let inner_wall = self.accel_extension(cfg, "inner_wall_acceleration");
        let top_surface = self.accel_extension(cfg, "top_surface_acceleration");

        let acceleration = if layer_index == 0 && initial_layer > 0.0 {
            initial_layer
        } else if bridge > 0.0
            && matches!(
                role,
                ExtrusionRole::BridgeInfill
                    | ExtrusionRole::InternalBridgeInfill
                    | ExtrusionRole::OverhangPerimeter
            )
        {
            bridge
        } else if sparse > 0.0 && matches!(role, ExtrusionRole::SparseInfill) {
            sparse
        } else if internal_solid > 0.0 && matches!(role, ExtrusionRole::InternalSolidInfill) {
            internal_solid
        } else if outer_wall > 0.0 && matches!(role, ExtrusionRole::OuterWall) {
            outer_wall
        } else if inner_wall > 0.0
            && matches!(role, ExtrusionRole::InnerWall | ExtrusionRole::ThinWall)
        {
            inner_wall
        } else if top_surface > 0.0 && matches!(role, ExtrusionRole::TopSolidInfill) {
            top_surface
        } else {
            default_acceleration
        };
        (acceleration + 0.5).floor() as u32
    }

    /// Canonical `GCode::travel_to` travel acceleration selection: gated on the
    /// master `default_acceleration > 0`, layer 0 uses
    /// `initial_layer_travel_acceleration`, later layers `travel_acceleration`;
    /// a non-positive selection suppresses emission.
    fn travel_acceleration_for(&self, cfg: &ResolvedConfig, layer_index: u32) -> u32 {
        if self.accel_extension(cfg, "default_acceleration") <= 0.0 {
            return 0;
        }
        let selected = if layer_index == 0 {
            self.accel_extension(cfg, "initial_layer_travel_acceleration")
        } else {
            self.accel_extension(cfg, "travel_acceleration")
        };
        if selected <= 0.0 {
            return 0;
        }
        (selected + 0.5).floor() as u32
    }

    /// Push a writer line as a `Raw` command (newline added by the serializer).
    fn push_writer_line(commands: &mut Vec<GCodeCommand>, text: &str) {
        let trimmed = text.trim_end_matches(['\n', '\r']);
        if !trimmed.is_empty() {
            commands.push(GCodeCommand::Raw {
                text: trimmed.to_string(),
            });
        }
    }

    /// Emit the print-move acceleration command for one entity, mirroring
    /// `GCodeWriter::set_acceleration_internal(Print, ...)`: clamp to
    /// `machine_max_acceleration_extruding.normal`, dedup on `last_accel`, emit
    /// nothing for zero or an unchanged value.
    fn emit_print_acceleration(
        &self,
        layer_index: u32,
        role: &ExtrusionRole,
        points: &[slicer_ir::Point3WithWidth],
        commands: &mut Vec<GCodeCommand>,
        state: &mut EmitState,
    ) {
        let cfg = self.config_for_tool(state.current_tool);
        let acceleration = self.print_acceleration_for(cfg, layer_index, role, points);
        if acceleration == 0 {
            return;
        }
        let limit = cfg
            .machine_max_acceleration_extruding
            .or(self.resolved_config.machine_max_acceleration_extruding);
        let acceleration = Self::clamp_to_machine_max(acceleration, limit);
        if acceleration == 0 || acceleration == state.last_accel {
            return;
        }
        state.last_accel = acceleration;
        let text = self
            .flavor
            .set_acceleration(acceleration, self.klipper_accel_to_decel_factor());
        Self::push_writer_line(commands, &text);
    }

    /// Emit the travel acceleration command for one travel, mirroring
    /// `GCodeWriter::set_acceleration_internal(Travel, ...)`: separate-travel
    /// flavors (`Marlin2`, `RepRapFirmware`, `Repetier`) dedup on
    /// `last_travel_accel`, while `Marlin` / `Klipper` share the print
    /// `last_accel` state and print-form command.
    fn emit_travel_acceleration(
        &self,
        layer_index: u32,
        commands: &mut Vec<GCodeCommand>,
        state: &mut EmitState,
    ) {
        let cfg = self.config_for_tool(state.current_tool);
        let acceleration = self.travel_acceleration_for(cfg, layer_index);
        if acceleration == 0 {
            return;
        }
        let limit = cfg
            .machine_max_acceleration_travel
            .or(self.resolved_config.machine_max_acceleration_travel);
        let acceleration = Self::clamp_to_machine_max(acceleration, limit);
        if acceleration == 0 {
            return;
        }
        if self.flavor.supports_separate_travel_acceleration() {
            if acceleration == state.last_travel_accel {
                return;
            }
            state.last_travel_accel = acceleration;
            if let Some(text) = self.flavor.set_travel_acceleration(acceleration) {
                Self::push_writer_line(commands, &text);
            }
        } else {
            if acceleration == state.last_accel {
                return;
            }
            state.last_accel = acceleration;
            let text = self
                .flavor
                .set_acceleration(acceleration, self.klipper_accel_to_decel_factor());
            Self::push_writer_line(commands, &text);
        }
    }

    /// `tool_change_on_wipe_tower`: push a zero-E travel move to the tower
    /// coordinates immediately before a tool change (`GCode.cpp`
    /// `WipeTowerIntegration::append_tcr2`). Gated on the prime tower being
    /// enabled and no belt purge tower taking over.
    fn push_pre_toolchange_tower_travel(
        &self,
        layer_index: u32,
        commands: &mut Vec<GCodeCommand>,
        state: &mut EmitState,
    ) {
        if !self.resolved_config.enable_prime_tower
            || !self.extension_bool("tool_change_on_wipe_tower", false)
            || self.extension_bool("belt_purge_tower_enabled", false)
        {
            return;
        }
        let x = self.extension_f32("wipe_tower_x", 10.0);
        let y = self.extension_f32("wipe_tower_y", 10.0);
        self.emit_travel_acceleration(layer_index, commands, state);
        commands.push(GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            z: None,
            e: None,
            f: self.travel_feedrate_for_layer_mm_per_min(layer_index),
            role: ExtrusionRole::Custom("Travel".to_string()),
        });
    }

    /// `z_hop` for `tool`, in mm: the per-tool value, else the global value,
    /// else canonical's 0.4 mm default.
    ///
    /// Canonical `GCode::_do_export` (`src/libslic3r/GCode.cpp`) lifts the
    /// inter-object travel to `m_max_layer_z + z_hop.get_at(incoming filament)`
    /// — the hop belongs to the **incoming** tool, not the live one. `z_hop` is
    /// declared only by `path-optimization-default`
    /// (`modules/core-modules/path-optimization-default/path-optimization-default.toml`:
    /// float, default 0.4, range 0–5), matching canonical's
    /// `ConfigOptionFloats` `{0.4}` and range.
    fn z_hop_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "z_hop", 0.4)
    }

    /// `retraction_length` for `tool`, in mm: the per-tool value, else the
    /// global value, else canonical's 0.8 mm default.
    ///
    /// Canonical `GCode::retract` (`src/libslic3r/GCode.cpp`) uses the live
    /// filament's retraction length. This is **not** the same key as
    /// [`Self::retract_length_for_tool`]: the typed
    /// `ResolvedConfig::retract_length` is wipe-tower's toolchange-length twin
    /// (default 2.0); toolchange synthesis sites use
    /// [`Self::retract_length_toolchange_for_tool`] (default 10.0).
    fn retraction_length_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retraction_length", 0.8)
    }

    /// `retraction_speed` for `tool`, in **mm/s**: the per-tool value, else the
    /// global value, else canonical's 30.0 mm/s default.
    ///
    /// Canonical `GCode::retract` (`src/libslic3r/GCode.cpp`) uses the live
    /// filament's retraction speed, declared in mm/s
    /// (`path-optimization-default`, default 30.0). The serialized `F` word is
    /// mm/min, so callers multiply by 60 (`30 mm/s → F1800`).
    fn retraction_speed_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retraction_speed", 30.0)
    }

    /// `retract_length_toolchange` for `tool`, in mm: per-tool override, else
    /// global, else canonical's 10.0 mm default (`Extruder::retract_length_toolchange`).
    fn retract_length_toolchange_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retract_length_toolchange", 10.0)
    }

    /// `retract_restart_extra` for `tool`, in mm: added to the normal unretract
    /// length (`Extruder::retract_restart_extra`, `GCodeWriter::retract`).
    fn retract_restart_extra_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retract_restart_extra", 0.0)
    }

    /// `retract_restart_extra_toolchange` for `tool`, in mm: added to the first
    /// unretract after a toolchange (`Extruder::retract_restart_extra_toolchange`,
    /// `GCodeWriter::retract_for_toolchange`).
    fn retract_restart_extra_toolchange_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retract_restart_extra_toolchange", 0.0)
    }

    /// `deretraction_speed` for `tool`, in mm/s; `0.0` means fall back to the
    /// active tool's retract speed (`Extruder::deretract_speed`).
    fn deretraction_speed_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "deretraction_speed", 0.0)
    }

    /// `retract_lift_above` for `tool`, in mm (inclusive lower Z lift bound).
    fn retract_lift_above_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retract_lift_above", 0.0)
    }

    /// `retract_lift_below` for `tool`, in mm (inclusive upper Z lift bound;
    /// `0.0` disables the upper bound).
    fn retract_lift_below_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retract_lift_below", 0.0)
    }

    /// `retraction_minimum_travel` for `tool`, in mm (default canonical `2.0`).
    fn retraction_minimum_travel_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "retraction_minimum_travel", 2.0)
    }

    /// `retract_when_changing_layer` for `tool` (default `false`).
    fn retract_when_changing_layer_for_tool(&self, tool: u32) -> bool {
        self.tool_extension_bool(tool, "retract_when_changing_layer", false)
    }

    /// `wipe` for `tool` (default `false`).
    fn wipe_for_tool(&self, tool: u32) -> bool {
        self.tool_extension_bool(tool, "wipe", false)
    }

    /// `wipe_distance` for `tool`, in mm (default canonical `1.0`).
    fn wipe_distance_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "wipe_distance", 1.0)
    }

    /// `retract_before_wipe` for `tool`, in percent magnitude (default `100`).
    fn retract_before_wipe_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_percent(tool, "retract_before_wipe", 100.0)
    }

    /// `retract_after_wipe` for `tool`, in percent magnitude (default `0`).
    fn retract_after_wipe_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_percent(tool, "retract_after_wipe", 0.0)
    }

    /// `z_hop_types` for `tool`: parsed hop shape, default canonical `slope`;
    /// unknown strings fail closed.
    fn z_hop_type_for_tool(&self, tool: u32) -> Result<ZHopType, GCodeEmitError> {
        let raw = self.tool_extension_str(tool, "z_hop_types", "slope");
        parse_z_hop_type(&raw)
    }

    /// Fail-closed preflight for `z_hop_types`: validates the global value and
    /// every per-tool override even when a stream has no Z-hop.
    fn validate_z_hop_types(&self) -> Result<(), GCodeEmitError> {
        self.z_hop_type_for_tool(0)?;
        for &tool in self.tool_configs.keys() {
            self.z_hop_type_for_tool(tool)?;
        }
        Ok(())
    }

    /// Fail-closed preflight for the P49 printer timing/cost keys
    /// (`machine_load_filament_time`, `machine_unload_filament_time`,
    /// `machine_tool_change_time`, `time_cost`): every configured value must
    /// be finite and non-negative. Canonical only declares a GUI `min = 0`
    /// hint and never enforces it; rejecting negatives here is the deliberate
    /// ticket-113-class divergence recorded in DEV-260(c). Unset (`None`) keys
    /// stay valid and cost-free.
    fn validate_printer_timing_costs(&self) -> Result<(), GCodeEmitError> {
        let cfg = &self.resolved_config;
        for (key, value) in [
            ("machine_load_filament_time", cfg.machine_load_filament_time),
            (
                "machine_unload_filament_time",
                cfg.machine_unload_filament_time,
            ),
            ("machine_tool_change_time", cfg.machine_tool_change_time),
            ("time_cost", cfg.time_cost),
        ] {
            if let Some(value) = value {
                if !value.is_finite() || value < 0.0 {
                    return Err(GCodeEmitError::Config(format!(
                        "{PRINTER_TIMING_NEGATIVE}: {key} must be finite and non-negative, \
                         got {value}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// `travel_slope` for `tool`, in degrees (default canonical `3.0`).
    fn travel_slope_for_tool(&self, tool: u32) -> f32 {
        self.tool_extension_f32(tool, "travel_slope", 3.0)
    }

    /// `use_firmware_retraction` (whole-print `coBool`, default `false`).
    fn firmware_retraction_enabled(&self) -> bool {
        self.extension_bool("use_firmware_retraction", false)
    }

    /// Effective retract/unretract mode for `mode`: `use_firmware_retraction`
    /// overrides every command to `Firmware`; otherwise the per-command
    /// `path-optimization-default` mode passes through unchanged.
    fn effective_retract_mode(&self, mode: slicer_ir::RetractMode) -> slicer_ir::RetractMode {
        if self.firmware_retraction_enabled() {
            slicer_ir::RetractMode::Firmware
        } else {
            mode
        }
    }

    /// `z_offset` (whole-print `coFloat`, default `0.0`), added to every
    /// emitted `Move` Z coordinate while `;Z:` comments stay unshifted.
    fn z_offset(&self) -> f32 {
        self.extension_f32("z_offset", 0.0)
    }

    /// `role_based_wipe_speed` hook (owned by packet 31): canonical
    /// `PrintConfig` default `true`; reads the extension when present.
    fn role_based_wipe_speed_enabled(&self) -> bool {
        self.extension_bool("role_based_wipe_speed", true)
    }

    /// Effective wipe speed in mm/s (`Wipe::calculateWipeRetractionLengths` /
    /// `Wipe::wipe`): current emitting role speed when `role_based_wipe_speed`
    /// is true, else `FeedrateConfig::wipe_speed`, floored at `10.0` mm/s.
    fn effective_wipe_speed_mm_s(&self, role: &ExtrusionRole) -> f32 {
        crate::scarf::effective_wipe_speed_mm_s(
            self.role_base_speed_mm_per_s(role),
            self.feedrate_config.wipe_speed,
            self.role_based_wipe_speed_enabled(),
        )
    }

    /// Active nozzle diameter in mm from the extension carrier (canonical
    /// default 0.4 mm).
    fn nozzle_diameter_mm(&self) -> f64 {
        crate::scarf::nozzle_diameter_mm(&self.resolved_config)
    }

    /// `retract_lift_enforce` for `tool`: parsed surface gate, default
    /// `all_surfaces`; unknown strings fail closed.
    fn retract_lift_enforce_for_tool(
        &self,
        tool: u32,
    ) -> Result<RetractLiftEnforce, GCodeEmitError> {
        let raw = self.tool_extension_str(tool, "retract_lift_enforce", "all_surfaces");
        parse_retract_lift_enforce(&raw)
    }

    /// Fail-closed preflight for `retract_lift_enforce`: validates the global
    /// value and every per-tool override even when a stream has no Z-hop.
    fn validate_retract_lift_enforce(&self) -> Result<(), GCodeEmitError> {
        self.retract_lift_enforce_for_tool(0)?;
        for &tool in self.tool_configs.keys() {
            self.retract_lift_enforce_for_tool(tool)?;
        }
        Ok(())
    }

    /// Canonical Z-lift gate (`GCode::retract` + `GCodeWriter::lazy_lift` /
    /// `eager_lift`): inclusive `layer_z >= above && (layer_z <= below ||
    /// below == 0.0)` bounds and `retract_lift_enforce` surface selection.
    fn should_lift(
        &self,
        layer_z: f32,
        is_bottom_layer: bool,
        last_non_gap_role: Option<&ExtrusionRole>,
        tool: u32,
    ) -> Result<bool, GCodeEmitError> {
        let above = self.retract_lift_above_for_tool(tool);
        let below = self.retract_lift_below_for_tool(tool);
        if !(layer_z >= above && (layer_z <= below || below == 0.0)) {
            return Ok(false);
        }
        let enforce = self.retract_lift_enforce_for_tool(tool)?;
        let top_surface = matches!(
            last_non_gap_role,
            Some(ExtrusionRole::TopSolidInfill) | Some(ExtrusionRole::Ironing)
        );
        Ok(match enforce {
            RetractLiftEnforce::AllSurfaces => true,
            RetractLiftEnforce::TopOnly => top_surface,
            RetractLiftEnforce::BottomOnly => is_bottom_layer,
            RetractLiftEnforce::TopAndBottom => is_bottom_layer || top_surface,
        })
    }

    /// Canonical `Extruder::deretract_speed` feedrate in mm/min
    /// (`int(floor(v + 0.5)) * 60`), falling back to the incoming retract
    /// speed's feedrate when `deretraction_speed` rounds to `<= 0` (including
    /// the canonical `0.0` same-as-retraction sentinel).
    fn deretraction_feedrate(&self, tool: u32, incoming_speed_mm_s: f32) -> f32 {
        let deretraction_speed = self.deretraction_speed_for_tool(tool);
        let rounded = (deretraction_speed + 0.5).floor() as i32;
        if rounded > 0 {
            rounded as f32 * 60.0
        } else {
            retract_feedrate(incoming_speed_mm_s)
        }
    }

    /// Sets the G-code dialect used for flavor-specific setup commands.
    /// Defaults to Marlin; `run_slice` feeds the resolved `gcode_flavor`.
    pub fn with_flavor(mut self, flavor: GcodeFlavor) -> Self {
        self.flavor = flavor;
        self
    }

    /// Whether pressure advance is enabled for `tool` (per-tool override
    /// wins, else the global `enable_pressure_advance`).
    fn pressure_advance_enabled_for_tool(&self, tool: u32) -> bool {
        self.tool_configs
            .get(&tool)
            .map(|c| c.enable_pressure_advance)
            .unwrap_or(self.resolved_config.enable_pressure_advance)
    }

    /// Pressure-advance value for `tool` (per-tool override wins, else global).
    fn pressure_advance_for_tool(&self, tool: u32) -> f32 {
        self.tool_configs
            .get(&tool)
            .map(|c| c.pressure_advance)
            .unwrap_or(self.resolved_config.pressure_advance)
    }

    /// Flavor-specific pressure-advance setup line for `tool`, or `None`
    /// when disabled or negative (canonical `GCodeWriter::set_pressure_advance`
    /// returns empty for `pa < 0`; `enable_pressure_advance == false` emits
    /// nothing at any value — the default path).
    ///
    /// Ported from canonical `GCode.cpp`'s toolchange/start sites, which gate
    /// on `enable_pressure_advance.get_at(id)` and emit
    /// `writer().set_pressure_advance(pressure_advance.get_at(id))`, plus the
    /// `m_pa_processor->resetPreviousPA` arm that rides the adaptive processor
    /// (ticket 42's returned keys — no processor here, so no reset).
    /// The text carries no trailing newline: `GCodeCommand::Raw` is rendered
    /// with the serializer's own newline (packet-267 Raw rule).
    fn pressure_advance_command_for_tool(&self, tool: u32) -> Option<GCodeCommand> {
        if !self.pressure_advance_enabled_for_tool(tool) {
            return None;
        }
        let pa = self.pressure_advance_for_tool(tool);
        if pa < 0.0 {
            return None;
        }
        let text = self.flavor.set_pressure_advance(pa);
        let text = text.trim_end_matches(['\n', '\r']).to_string();
        if text.is_empty() {
            return None;
        }
        Some(GCodeCommand::Raw { text })
    }

    /// Sets the extrusion mode.
    ///
    /// - `relative = true`  → emits `M83` (relative-E); must match the serializer.
    /// - `relative = false` → emits `M82` (absolute-E); must match the serializer.
    pub fn with_extrusion_mode(mut self, relative: bool) -> Self {
        self.relative = relative;
        self
    }

    /// Sets the resolved slicer config (precision / simplification parameters).
    pub fn with_resolved_config(mut self, cfg: ResolvedConfig) -> Self {
        self.resolved_config = cfg;
        self
    }

    /// Resolves the feedrate (in mm/min) for a given extrusion role and speed factor multiplier.
    ///
    /// This retains ADR-0052's role/factor semantics: it selects the configured
    /// base speed for `role` and delegates factor clamping and conversion to
    /// `feedrate_from_base_mm_per_s`, the sole clamp/conversion seam shared by
    /// explicit and automatic speeds. Canonical `GCode::_extrude` resonance
    /// avoidance adjusts `OuterWall` factored speeds when enabled; with the
    /// default config (`resonance_avoidance = false`) the arithmetic is
    /// byte-identical to the pre-packet path. Returns `None` when the
    /// resonance-avoidance keys carry malformed values.
    pub fn resolve_feedrate(&self, role: &ExtrusionRole, speed_factor: f32) -> Option<f32> {
        let resonance = self.resonance_avoidance_config().ok()?;
        let base_speed = self.role_base_speed_mm_per_s(role);
        Some(self.feedrate_from_base_mm_per_s_with_resonance(
            role,
            base_speed,
            speed_factor,
            resonance,
        ))
    }

    /// Role-only dispatch of the configured base speed (mm/s).
    ///
    /// Exactly zero is the Phase-C automatic-volumetric placeholder for
    /// extrusion moves; `resolve_extrusion_feedrate` replaces it with the
    /// active tool's volumetric maximum over the move's `mm3_per_mm`. This
    /// helper stays context-free so it can be shared by `resolve_feedrate`.
    fn role_base_speed_mm_per_s(&self, role: &ExtrusionRole) -> f32 {
        match role {
            ExtrusionRole::OuterWall => self.feedrate_config.outer_wall_speed,
            ExtrusionRole::InnerWall => self.feedrate_config.inner_wall_speed,
            ExtrusionRole::ThinWall => self.feedrate_config.thin_wall_speed,
            // Canonical `GCode::_extrude`: `erOverhangPerimeter` uses
            // `bridge_speed` as its base role speed.
            ExtrusionRole::OverhangPerimeter => self.feedrate_config.bridge_speed,
            ExtrusionRole::TopSolidInfill => self.feedrate_config.top_surface_speed,
            ExtrusionRole::BottomSolidInfill => self.feedrate_config.bottom_surface_speed,
            // Canonical `internal_solid_infill_speed` (`PrintConfig.cpp`
            // `init_fff_params`, default 100) drives this role directly
            // (wayfinder ticket 133 retargeted this arm from the sparse
            // alias). The default equals `sparse_infill_speed`'s, so the
            // default path is unchanged.
            ExtrusionRole::InternalSolidInfill => self.feedrate_config.internal_solid_infill_speed,
            ExtrusionRole::SparseInfill => self.feedrate_config.sparse_infill_speed,
            ExtrusionRole::BridgeInfill => self.feedrate_config.bridge_speed,
            ExtrusionRole::InternalBridgeInfill => resolve_internal_bridge_speed_mm(
                self.feedrate_config.internal_bridge_speed,
                self.feedrate_config.bridge_speed,
            ),
            ExtrusionRole::SupportMaterial => self.feedrate_config.support_speed,
            ExtrusionRole::SupportInterface => self.feedrate_config.support_interface_speed,
            ExtrusionRole::SupportBaseInterface => self.feedrate_config.support_interface_speed,
            ExtrusionRole::Skirt => self.feedrate_config.skirt_speed,
            ExtrusionRole::Brim => self.feedrate_config.skirt_speed,
            // Canonical purge paths are capped by both the configured tower
            // maximum and the sparse-infill speed used for the purge grid.
            ExtrusionRole::WipeTower => self
                .feedrate_config
                .wipe_tower_max_purge_speed
                .min(self.feedrate_config.sparse_infill_speed),
            ExtrusionRole::PrimeTower => self.feedrate_config.prime_tower_speed,
            ExtrusionRole::Ironing => {
                if self.feedrate_config.filament_ironing_speed > 0.0 {
                    self.feedrate_config.filament_ironing_speed
                } else {
                    self.feedrate_config.ironing_speed
                }
            }
            ExtrusionRole::Custom(s) => match s.as_str() {
                "Travel" => self.feedrate_config.travel_speed,
                "Wipe" => self.feedrate_config.wipe_speed,
                "GapInfill" => self.feedrate_config.gap_infill_speed,
                _ => self.feedrate_config.outer_wall_speed,
            },
            ExtrusionRole::GapFill => self.feedrate_config.gap_infill_speed,
            ExtrusionRole::RaftInfill => self.feedrate_config.outer_wall_speed,
        }
    }

    /// Applies ADR-0052's `clamp(0.05, 5.0)` factor clamp and the mm/s → mm/min
    /// `F` conversion to an already-selected `base_speed_mm_per_s`.
    ///
    /// The multiply runs in f64 and is rounded (3 decimals) before narrowing so
    /// automatic quotients such as `8.0 / (0.4 × 0.2 × 1.0)` cannot drop a
    /// millidegree to f32 product rounding (e.g. F8999.999). Explicit speeds
    /// are unaffected in practice: their inputs are exactly representable at
    /// the values the tests pin (F1800, F6000, …), so the narrowed result is
    /// identical to the previous f32 arithmetic.
    fn feedrate_from_base_mm_per_s(&self, base_speed_mm_per_s: f32, speed_factor: f32) -> f32 {
        let clamped_factor = speed_factor.clamp(0.05, 5.0);
        let f_value = (base_speed_mm_per_s as f64) * 60.0 * (clamped_factor as f64);
        let rounded = (f_value * 1000.0).round() / 1000.0;
        rounded as f32
    }

    /// ADR-0052 clamp/conversion seam plus canonical `GCode::_extrude`
    /// resonance avoidance on the factored mm/s speed for `OuterWall`.
    ///
    /// When avoidance is off or the role is not `OuterWall`, delegates
    /// directly to [`Self::feedrate_from_base_mm_per_s`] so the default path
    /// keeps its exact arithmetic.
    fn feedrate_from_base_mm_per_s_with_resonance(
        &self,
        role: &ExtrusionRole,
        base_speed_mm_per_s: f32,
        speed_factor: f32,
        resonance: ResonanceAvoidanceConfig,
    ) -> f32 {
        if !resonance.enabled || !matches!(role, ExtrusionRole::OuterWall) {
            return self.feedrate_from_base_mm_per_s(base_speed_mm_per_s, speed_factor);
        }
        let clamped_factor = speed_factor.clamp(0.05, 5.0);
        let factored_speed_mm_per_s = (base_speed_mm_per_s as f64) * (clamped_factor as f64);
        let adjusted_speed_mm_per_s =
            resonance_adjusted_speed_mm_per_s(role, factored_speed_mm_per_s, resonance);
        let f_value = adjusted_speed_mm_per_s * 60.0;
        let rounded = (f_value * 1000.0).round() / 1000.0;
        rounded as f32
    }

    /// Resolves the feedrate (mm/min) for one extrusion move of `role` on
    /// `tool`, replacing a configured zero base speed with the Phase-C
    /// automatic volumetric speed.
    ///
    /// The automatic base is `filament_max_volumetric_speed / mm3_per_mm` where
    /// `mm3_per_mm = width × height_delta × flow_factor` (mm³/mm), matching
    /// canonical `GCode::_extrude`. The maximum is read through
    /// [`ResolvedConfig::filament_max_volumetric_speed`] (the registered
    /// extension carrier): the active tool's resolved value wins, and only a
    /// tool with no resolved entry at all falls back to the resolved global
    /// value. A narrower entry that is present but invalid or explicitly zero
    /// fails closed instead of widening to the global maximum.
    ///
    /// Geometry, capacity, the derived product/quotient, and the final rounded
    /// `F` must be finite and positive; the speed factor must be finite and
    /// retains the normal clamp even when negative. Canonical has no visible
    /// invalid-geometry guard, so this emitter fails closed with
    /// `GCodeEmitError::Emit` instead of emitting `F0`/`FNaN`.
    ///
    /// The resolved mm/s base always flows through the same
    /// `feedrate_from_base_mm_per_s` conversion (and therefore the same
    /// `clamp(0.05, 5.0)` factor application) as explicit speeds: there is no
    /// parallel `F` pathway.
    fn resolve_extrusion_feedrate(
        &self,
        role: &ExtrusionRole,
        tool: u32,
        layer_index: u32,
        speed_factor: f32,
        width: f32,
        height_delta: f32,
        flow_factor: f32,
        small_perimeter_override: Option<f32>,
        sloped_cfg: Option<&crate::scarf::SeamScarfConfig>,
    ) -> Result<f32, GCodeEmitError> {
        let resonance = self
            .resonance_avoidance_config()
            .map_err(GCodeEmitError::Config)?;
        let mut base_speed = self.role_base_speed_mm_per_s(role);
        if let Some(cfg) = sloped_cfg {
            if matches!(role, ExtrusionRole::OuterWall | ExtrusionRole::InnerWall) {
                base_speed = cfg.scarf_speed_cap_mm_s(base_speed);
            }
        }
        let mut adjusted_base = self.adjust_layer_speed(role, base_speed, layer_index);
        if let Some(small_perimeter_base) = small_perimeter_override {
            // Canonical `GCode::extrude_loop` small-perimeter speed
            // (`speed_for_path`): a wall loop at or under the gate replaces
            // the blended role base outright (fallback, never composition).
            adjusted_base = small_perimeter_base;
        }
        if base_speed != 0.0 || adjusted_base != 0.0 {
            // A nonzero base, or a first-layer / over-raft / skirt override
            // that already selected a speed from a zero placeholder base (e.g.
            // `skirt_speed = 0` on layer 0), bypasses the volumetric AUTO
            // branch. Canonical's auto branch only fires when no speed was
            // selected at all; the first-layer branch then replaces it.
            return Ok(self.feedrate_from_base_mm_per_s_with_resonance(
                role,
                adjusted_base,
                speed_factor,
                resonance,
            ));
        }

        // A non-finite factor cannot be clamped meaningfully (`f32::clamp`
        // propagates NaN and saturates infinities), and the automatic branch
        // owns the final-`F` safety contract: reject it outright rather than
        // emitting an `F` derived from a malformed multiplier. Finite factors
        // keep the ADR-0052 `clamp(0.05, 5.0)` behaviour untouched.
        if !speed_factor.is_finite() {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: speed factor must be finite, got {speed_factor}"
            )));
        }

        if !(width.is_finite() && width > 0.0) {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: move width must be finite and positive, got {width}"
            )));
        }
        if !(height_delta.is_finite() && height_delta > 0.0) {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: layer height must be finite and positive, got \
                 {height_delta}"
            )));
        }
        if !(flow_factor.is_finite() && flow_factor > 0.0) {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: flow factor must be finite and positive, got \
                 {flow_factor}"
            )));
        }

        // f64 intermediate: `width × height × flow` in f32 can shave the decimal
        // product (0.4 × 0.2 → 0.08000001), turning the canonical F9000 quotient
        // into an off-by-one-milliodegree F8999.999. Canonical `GCode::_extrude`
        // computes this quotient in doubles; match that here.
        let mm3_per_mm = (width as f64) * (height_delta as f64) * (flow_factor as f64);
        if !(mm3_per_mm.is_finite() && mm3_per_mm > 0.0) {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: derived mm3_per_mm must be finite and positive, got \
                 {mm3_per_mm}"
            )));
        }

        // Tool-specific resolved value wins; absent tool falls back to global.
        // The maximum is read through `ResolvedConfig::filament_max_volumetric_speed`,
        // the registered-extension accessor, so the emitter never touches the
        // raw carrier type itself. A present-but-malformed narrower entry fails
        // closed here: it must never widen to an unrelated global placeholder,
        // and neither may an explicitly zero entry.
        let max_volumetric_speed = match self.tool_configs.get(&tool) {
            Some(tool_config) => tool_config
                .filament_max_volumetric_speed()
                .map_err(|error| {
                    GCodeEmitError::Emit(format!(
                    "automatic volumetric speed: filament_max_volumetric_speed for tool {tool} is \
                     invalid for role {role:?}: {error}"
                ))
                })?,
            None => self
                .resolved_config
                .filament_max_volumetric_speed()
                .map_err(|error| {
                    GCodeEmitError::Emit(format!(
                        "automatic volumetric speed: filament_max_volumetric_speed for the global \
                         config is invalid for role {role:?} on tool {tool}: {error}"
                    ))
                })?,
        };
        if !(max_volumetric_speed.is_finite() && max_volumetric_speed > 0.0) {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: filament_max_volumetric_speed must be finite and \
                 positive for role {role:?} on tool {tool}, got {max_volumetric_speed}"
            )));
        }

        let speed_mm_per_s = max_volumetric_speed / mm3_per_mm;
        if !speed_mm_per_s.is_finite() || speed_mm_per_s <= 0.0 {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: derived speed must be finite and positive, got \
                 {speed_mm_per_s} (max={max_volumetric_speed}, mm3_per_mm={mm3_per_mm})"
            )));
        }

        // Narrow only after the quotient is validated; the f64→f32 step can
        // itself overflow or underflow for pathological (but finite) quotients.
        let base_speed = speed_mm_per_s as f32;
        if !base_speed.is_finite() || base_speed <= 0.0 {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: derived speed overflows f32, got {speed_mm_per_s} \
                 (max={max_volumetric_speed}, mm3_per_mm={mm3_per_mm})"
            )));
        }

        // Same conversion and factor clamp as every explicit speed: no parallel
        // F pathway (ADR-0052). The conversion itself can still produce a
        // non-finite or zero `F` from a finite base (large base × 60 × clamped
        // factor overflows f32; a tiny base rounds to `F0`), so the actual
        // returned value — not just the inputs that seeded it — must be
        // validated before it reaches the command stream.
        let adjusted = self.adjust_layer_speed(role, base_speed, layer_index);
        let f_value = self.feedrate_from_base_mm_per_s_with_resonance(
            role,
            adjusted,
            speed_factor,
            resonance,
        );
        if !(f_value.is_finite() && f_value > 0.0) {
            return Err(GCodeEmitError::Emit(format!(
                "automatic volumetric speed: derived feedrate must be finite and positive after \
                 the factor clamp and conversion, got {f_value} (base={base_speed} mm/s, \
                 factor={speed_factor})"
            )));
        }
        Ok(f_value)
    }

    /// Applies canonical `GCode::_extrude` first-layer and `slow_down_layers`
    /// speed adjustment for `layer_index` (`support_raft_layers`-aware).
    fn adjust_layer_speed(
        &self,
        role: &ExtrusionRole,
        base_speed_mm_per_s: f32,
        layer_index: u32,
    ) -> f32 {
        adjust_layer_speed_mm_per_s(
            role,
            base_speed_mm_per_s,
            layer_index,
            raft_layers_from_config(&self.resolved_config),
            self.resolved_config.slow_down_layers(),
            &self.feedrate_config,
        )
    }

    /// Reads and validates `resonance_avoidance`,
    /// `min_resonance_avoidance_speed`, and `max_resonance_avoidance_speed`
    /// from the resolved-config extension carrier.
    fn resonance_avoidance_config(&self) -> Result<ResonanceAvoidanceConfig, String> {
        ResonanceAvoidanceConfig::from_resolved_config(&self.resolved_config)
    }
}

/// Validated resonance-avoidance settings (`PrintConfig.cpp`
/// `PrintConfigDef::init_fff_params`: `coBool` false, `coFloat` 70, `coFloat`
/// 120; canonical `GCode::_extrude`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ResonanceAvoidanceConfig {
    enabled: bool,
    min_speed_mm_s: f32,
    max_speed_mm_s: f32,
}

impl ResonanceAvoidanceConfig {
    fn from_resolved_config(config: &ResolvedConfig) -> Result<Self, String> {
        let (min_speed_mm_s, max_speed_mm_s) = config.resonance_avoidance_speeds()?;
        Ok(Self {
            enabled: config.resonance_avoidance()?,
            min_speed_mm_s,
            max_speed_mm_s,
        })
    }
}

/// Canonical `GCode::_extrude` (`GCode.cpp`) resonance-avoidance speed
/// adjustment for `ExtrusionRole::OuterWall` (`erExternalPerimeter`).
///
/// Applied to the factored speed (after ADR-0052 clamp) in mm/s:
/// - above `max` → unchanged (canonical clears `m_resonance_avoidance` for
///   the point);
/// - below `max` and strictly below the midpoint
///   `min + (max - min) / 2` → `min(speed, min)`;
/// - below `max` at or above the midpoint → `max` (boost);
/// - any non-`OuterWall` role or avoidance off → unchanged.
///
/// With the unsupported volumetric re-cap omitted, canonical's `ref_speed`
/// and `speed` collapse to the single factored speed, so the per-loop flag
/// becomes a pure per-point predicate (DEV-260(b)(c)).
fn resonance_adjusted_speed_mm_per_s(
    role: &ExtrusionRole,
    factored_speed_mm_per_s: f64,
    resonance: ResonanceAvoidanceConfig,
) -> f64 {
    if !resonance.enabled || !matches!(role, ExtrusionRole::OuterWall) {
        return factored_speed_mm_per_s;
    }
    let min = f64::from(resonance.min_speed_mm_s);
    let max = f64::from(resonance.max_speed_mm_s);
    let mut speed = factored_speed_mm_per_s;
    let avoidance_enabled_for_point = factored_speed_mm_per_s <= max;
    if avoidance_enabled_for_point && speed < max {
        let midpoint = min + ((max - min) / 2.0);
        if speed < midpoint {
            speed = speed.min(min);
        } else {
            speed = max;
        }
    }
    speed
}

/// Canonical `ExtrusionEntity.hpp::is_perimeter` role set:
/// `erPerimeter || erExternalPerimeter || erOverhangPerimeter`.
fn is_perimeter_role(role: &ExtrusionRole) -> bool {
    matches!(
        role,
        ExtrusionRole::OuterWall
            | ExtrusionRole::InnerWall
            | ExtrusionRole::ThinWall
            | ExtrusionRole::OverhangPerimeter
    )
}

/// Planar loop length in millimetres, summing `hypot(dx, dy)` over consecutive
/// entity points. The closing repeat (`points.first().xy == points.last().xy`)
/// contributes zero.
fn planar_length_mm(points: &[Point3WithWidth]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let dx = f64::from(pair[1].x) - f64::from(pair[0].x);
            let dy = f64::from(pair[1].y) - f64::from(pair[0].y);
            dx.hypot(dy)
        })
        .sum()
}

/// Canonical `GCode::extrude_loop` (`GCode.cpp`) small-perimeter speed
/// override: when `threshold > 0`, `role` is a wall perimeter
/// (`OuterWall`/`InnerWall`/`ThinWall`, canonical `is_perimeter`), the entity
/// is a closed loop (`ExtrusionPath3D::is_closed`), and its planar length is
/// at or under the `SMALL_PERIMETER_LENGTH` circumference
/// (`threshold * 2 * PI`, `libslic3r.h`), returns the replacement base speed
/// in mm/s:
///
/// - a magnitude of `0` selects the canonical auto arm (`outer * 0.5`);
/// - a percent magnitude resolves against the live `outer_wall_speed`;
/// - an absolute magnitude is returned as-is.
///
/// A non-positive resolved value (or any ineligible entity) returns `None`,
/// leaving the blended role base unchanged. The caller applies the returned
/// speed as a replacement over the layer-adjusted role base (the gate wraps
/// the first-layer / `slow_down_layers` blend, never composed with it), and
/// the single `feedrate_from_base_mm_per_s` conversion seam still applies the
/// move's speed factor.
fn small_perimeter_f(
    role: &ExtrusionRole,
    points: &[Point3WithWidth],
    is_closed: bool,
    threshold_mm: f32,
    speed_value: ResolvedFloatOrPercent,
    outer_wall_speed_mm_s: f32,
) -> Option<f32> {
    if !(threshold_mm.is_finite() && threshold_mm > 0.0) || !is_perimeter_role(role) || !is_closed {
        return None;
    }
    let gate_mm = f64::from(threshold_mm) * 2.0 * std::f64::consts::PI;
    if planar_length_mm(points) > gate_mm {
        return None;
    }
    let outer = f64::from(outer_wall_speed_mm_s);
    let resolved = if speed_value.value == 0.0 {
        outer * 0.5
    } else if speed_value.is_percent {
        speed_value.value / 100.0 * outer
    } else {
        speed_value.value
    };
    let resolved = resolved as f32;
    (resolved.is_finite() && resolved > 0.0).then_some(resolved)
}

/// Reads `support_raft_layers` from the resolved-config extension carrier
/// (`Int` clamped to `>= 0`, matching `extension_u32` in
/// `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`).
fn raft_layers_from_config(config: &ResolvedConfig) -> u32 {
    match config.extensions.get("support_raft_layers") {
        Some(ConfigValue::Int(value)) => (*value).max(0) as u32,
        _ => 0,
    }
}

/// Canonical `GCode::_extrude` (`GCode.cpp`) layer-aware speed selection:
/// first-layer / over-raft speeds, the `slow_down_layers` linear ramp, and the
/// post-branch `skirt_speed` override. The ramp computes in `f64` matching
/// `libslic3r.h::lerp` and narrows before `feedrate_from_base_mm_per_s`, so the
/// blend ratio never passes through the ADR-0052 speed-factor clamp.
fn adjust_layer_speed_mm_per_s(
    role: &ExtrusionRole,
    base_speed_mm_per_s: f32,
    layer_index: u32,
    raft_layers: u32,
    slow_down_layers: u32,
    feedrate_config: &FeedrateConfig,
) -> f32 {
    let on_first_layer = layer_index == 0;
    let object_layer_over_raft = raft_layers > 0 && layer_index == raft_layers;
    let mut speed = base_speed_mm_per_s;
    if on_first_layer || object_layer_over_raft {
        speed = if matches!(role, ExtrusionRole::BottomSolidInfill) {
            feedrate_config.initial_layer_infill_speed
        } else if is_perimeter_role(role) || matches!(role, ExtrusionRole::Brim) {
            feedrate_config.initial_layer_speed
        } else {
            feedrate_config.initial_layer_infill_speed
        };
    } else if slow_down_layers > 1
        && layer_index > raft_layers
        && layer_index.saturating_sub(raft_layers) < slow_down_layers
        && !matches!(role, ExtrusionRole::BottomSolidInfill | ExtrusionRole::Brim)
    {
        let first_layer_speed = if is_perimeter_role(role) {
            feedrate_config.initial_layer_speed
        } else {
            feedrate_config.initial_layer_infill_speed
        };
        let speed_f64 = f64::from(base_speed_mm_per_s);
        let first_f64 = f64::from(first_layer_speed);
        if first_f64 < speed_f64 {
            let t = f64::from(layer_index - raft_layers) / f64::from(slow_down_layers);
            let blended = (1.0 - t) * first_f64 + t * speed_f64;
            speed = speed_f64.min(blended) as f32;
        }
    }
    if matches!(role, ExtrusionRole::Skirt) && feedrate_config.skirt_speed > 0.0 {
        speed = feedrate_config.skirt_speed;
    }
    speed
}

/// Canonical `ExtrusionEntity.hpp::is_infill` role set: the seven roles
/// `GCode::_extrude` resolves through `infill_jerk`.
fn is_infill_jerk_role(role: &ExtrusionRole) -> bool {
    matches!(
        role,
        ExtrusionRole::BridgeInfill
            | ExtrusionRole::InternalBridgeInfill
            | ExtrusionRole::SparseInfill
            | ExtrusionRole::InternalSolidInfill
            | ExtrusionRole::TopSolidInfill
            | ExtrusionRole::BottomSolidInfill
            | ExtrusionRole::Ironing
    )
}

/// Canonical `GCode::_extrude` XY jerk selection (`GCode.cpp`): master-gated on
/// `default_jerk > 0`, with layer-0 initial-layer, outer-wall, inner-wall,
/// top-surface, and seven-role infill arms falling back to `default_jerk`.
fn select_print_jerk(jerk: &JerkConfig, role: &ExtrusionRole, first_layer: bool) -> f32 {
    if jerk.default_jerk <= 0.0 {
        return 0.0;
    }
    if first_layer && jerk.initial_layer_jerk > 0.0 {
        jerk.initial_layer_jerk
    } else if jerk.outer_wall_jerk > 0.0 && matches!(role, ExtrusionRole::OuterWall) {
        jerk.outer_wall_jerk
    } else if jerk.inner_wall_jerk > 0.0
        && matches!(role, ExtrusionRole::InnerWall | ExtrusionRole::ThinWall)
    {
        jerk.inner_wall_jerk
    } else if jerk.top_surface_jerk > 0.0 && matches!(role, ExtrusionRole::TopSolidInfill) {
        jerk.top_surface_jerk
    } else if jerk.infill_jerk > 0.0 && is_infill_jerk_role(role) {
        jerk.infill_jerk
    } else {
        jerk.default_jerk
    }
}

/// Canonical `GCode::travel_to` XY jerk selection (`GCode.cpp`): master-gated
/// on `default_jerk > 0`; layer 0 uses `initial_layer_travel_jerk`, later
/// layers use `travel_jerk`, and a zero selection suppresses the command.
fn select_travel_jerk(jerk: &JerkConfig, first_layer: bool) -> f32 {
    if jerk.default_jerk <= 0.0 {
        return 0.0;
    }
    if first_layer {
        if jerk.initial_layer_travel_jerk > 0.0 {
            jerk.initial_layer_travel_jerk
        } else {
            0.0
        }
    } else if jerk.travel_jerk > 0.0 {
        jerk.travel_jerk
    } else {
        0.0
    }
}

/// Returns true if two extrusion roles are functionally equal for ;TYPE: labeling.
fn role_equals(a: &ExtrusionRole, b: &ExtrusionRole) -> bool {
    match (a, b) {
        (ExtrusionRole::OuterWall, ExtrusionRole::OuterWall) => true,
        (ExtrusionRole::InnerWall, ExtrusionRole::InnerWall) => true,
        (ExtrusionRole::ThinWall, ExtrusionRole::ThinWall) => true,
        (ExtrusionRole::OverhangPerimeter, ExtrusionRole::OverhangPerimeter) => true,
        (ExtrusionRole::TopSolidInfill, ExtrusionRole::TopSolidInfill) => true,
        (ExtrusionRole::BottomSolidInfill, ExtrusionRole::BottomSolidInfill) => true,
        (ExtrusionRole::InternalSolidInfill, ExtrusionRole::InternalSolidInfill) => true,
        (ExtrusionRole::SparseInfill, ExtrusionRole::SparseInfill) => true,
        (ExtrusionRole::BridgeInfill, ExtrusionRole::BridgeInfill) => true,
        (ExtrusionRole::InternalBridgeInfill, ExtrusionRole::InternalBridgeInfill) => true,
        (ExtrusionRole::SupportMaterial, ExtrusionRole::SupportMaterial) => true,
        (ExtrusionRole::SupportInterface, ExtrusionRole::SupportInterface) => true,
        (ExtrusionRole::Skirt, ExtrusionRole::Skirt) => true,
        (ExtrusionRole::Brim, ExtrusionRole::Brim) => true,
        (ExtrusionRole::WipeTower, ExtrusionRole::WipeTower) => true,
        (ExtrusionRole::PrimeTower, ExtrusionRole::PrimeTower) => true,
        (ExtrusionRole::Ironing, ExtrusionRole::Ironing) => true,
        // These three arms were missing: two consecutive entities of any of
        // these roles fell through to `_ => false` and re-emitted an identical
        // `;TYPE:` label even though the role did not change. Pinned by
        // `same_role_entities_emit_one_type_label_including_gap_fill`
        // (`crates/slicer-gcode/tests/gcode_emit_tdd.rs`).
        (ExtrusionRole::GapFill, ExtrusionRole::GapFill) => true,
        (ExtrusionRole::SupportBaseInterface, ExtrusionRole::SupportBaseInterface) => true,
        (ExtrusionRole::RaftInfill, ExtrusionRole::RaftInfill) => true,
        (ExtrusionRole::Custom(a_str), ExtrusionRole::Custom(b_str)) => a_str == b_str,
        _ => false,
    }
}

#[cfg(feature = "orca-compat")]
pub use crate::compat::orca::orca_type_label;

/// Print-wide emission state threaded through
/// [`DefaultGCodeEmitter::emit_instance`].
///
/// The fields split into the accumulation that must survive across instances
/// (`current_tool`, `filament_per_tool`, `filament_used_mm`,
/// `emitted_layer_count`, `max_printed_z`) and the per-row carry the driver
/// re-seeds between instances (`e_position`, `prev_layer_z`, `prev_role`,
/// `last_height_delta`) — packet 58's per-instance state contract.
#[derive(Debug, Clone)]
struct EmitState {
    /// Tool the emitter currently has selected.
    current_tool: u32,
    /// Cumulative E position of the last emitted extrusion move.
    e_position: f32,
    /// Z of the most recent emitted row, for the next `;HEIGHT:` delta.
    prev_layer_z: Option<f32>,
    /// Last non-zero height delta; seeds a first layer's `;HEIGHT:`.
    last_height_delta: f32,
    /// Role of the most recently emitted entity, for `;TYPE:` de-duplication.
    prev_role: Option<ExtrusionRole>,
    /// Width of the most recently emitted extrusion entity, for `;WIDTH:`
    /// de-duplication (mirrors OrcaSlicer `GCode::m_last_width`).
    prev_width: Option<f32>,
    /// Filament consumed per tool (mm), accumulated across instances.
    filament_per_tool: HashMap<u32, f32>,
    /// Dense per-tool filament totals, materialised by
    /// [`Self::build_filament_used_mm`] once the walk finishes.
    filament_used_mm: Vec<f32>,
    /// Layer rows emitted so far, across every instance. Drives
    /// `; total layer number:` and must equal the number of emitted
    /// `;LAYER_CHANGE` markers: rows that produce no g-code moves are skipped
    /// so the viewer's layer list stays gap-free.
    emitted_layer_count: u32,
    /// Highest Z of any emitted row so far (drives the inter-object lift).
    max_printed_z: f32,
    /// Bed-temperature writer state mirroring `GCodeWriter::m_last_bed_temperature`.
    /// Zero until a start-time sync (non-Klipper) or a layer-2 / by-object
    /// transition updates it.
    last_bed_temperature: i64,
    /// Number of non-empty instances emitted so far; the first instance seeds
    /// the bed writer state from the start-time rule (Klipper skips it).
    finished_instances: u32,
    /// Last emitted print/combined acceleration (`GCodeWriter::m_last_acceleration`).
    last_accel: u32,
    /// Last emitted separate-travel acceleration
    /// (`GCodeWriter::m_last_travel_acceleration`).
    last_travel_accel: u32,
    /// Shared `GCodeWriter::m_last_jerk` writer state across print and travel
    /// jerk commands.
    last_jerk: f32,
    /// Set when a `ToolChange` is emitted inside `emit_instance`; the next
    /// emitted `Unretract` consumes it for `retract_restart_extra_toolchange`.
    pending_toolchange_restart: bool,
    /// Last emitted non-gap extrusion role (`GCode::m_last_notgapfill_extrusion_role`)
    /// for `retract_lift_enforce` top-surface gating.
    last_non_gap_role: Option<ExtrusionRole>,
}

impl EmitState {
    /// Fresh state for a print that has emitted nothing yet.
    fn new(config: &ResolvedConfig) -> Self {
        Self {
            // The physical starting tool: `emit_instance`'s layer-boundary
            // reset emits the initial T<n> when the first extrusion needs
            // another tool, so this must stay 0.
            current_tool: 0,
            e_position: 0.0,
            prev_layer_z: None,
            // The seed matters: the first layer's volumetric E is
            // width × height × length, and a hardcoded 0.2 mm over-extruded
            // the first layer ~2× whenever initial_layer_print_height was
            // 0.1 mm.
            last_height_delta: config.initial_layer_print_height as f32,
            prev_role: None,
            prev_width: None,
            filament_per_tool: HashMap::new(),
            filament_used_mm: Vec::new(),
            emitted_layer_count: 0,
            max_printed_z: 0.0,
            last_bed_temperature: 0,
            finished_instances: 0,
            last_accel: 0,
            last_travel_accel: 0,
            last_jerk: 0.0,
            pending_toolchange_restart: false,
            last_non_gap_role: None,
        }
    }

    /// Materialise [`Self::filament_used_mm`] (dense, indexed by tool) from the
    /// accumulated per-tool totals.
    fn build_filament_used_mm(&mut self) -> Result<(), GCodeEmitError> {
        let max_tool = self.filament_per_tool.keys().max().copied().unwrap_or(0);
        // Defense-in-depth: reject any tool index that would cause a multi-GB
        // allocation regardless of how the garbage id got here (WI-4 guard).
        if max_tool >= MAX_PLAUSIBLE_TOOLS {
            return Err(GCodeEmitError::ToolIndexOutOfRange {
                tool: max_tool,
                max: MAX_PLAUSIBLE_TOOLS - 1,
            });
        }
        let mut filament_used_mm = vec![0.0; (max_tool + 1) as usize];
        for (&tool, &amount) in &self.filament_per_tool {
            filament_used_mm[tool as usize] = amount;
        }
        // Ensure at least one entry
        if filament_used_mm.is_empty() {
            filament_used_mm.push(0.0);
        }
        self.filament_used_mm = filament_used_mm;
        Ok(())
    }
}

/// Per-print object-run marker plan (`exclude_object`, `gcode_label_objects`;
/// packet orca-feature-gaps_24).
///
/// Built once per emission from the sorted unique raw object IDs so firmware
/// tokens, `M486` ordinals, and leading `EXCLUDE_OBJECT_DEFINE` / `M486`
/// definitions are deterministic across layers and instances, matching
/// canonical `GCode::set_object_info` / `GCode::process_layer` (`GCode.cpp`).
struct ObjectMarkerPlan {
    exclude_object: bool,
    label_objects: bool,
    flavor: GcodeFlavor,
    ids_sorted: Vec<String>,
}

/// Firmware object token: `pnp_` + lowercase UTF-8 hex of the raw ID (total,
/// collision-free, injection-safe).
fn object_firmware_token(id: &str) -> String {
    let mut token = String::with_capacity(4 + id.len() * 2);
    token.push_str("pnp_");
    for byte in id.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(token, "{byte:02x}");
    }
    token
}

/// Human comment object ID: replace `\r` and `\n` with `_` so no ID can
/// inject a G-code line.
fn sanitize_object_comment_id(id: &str) -> String {
    id.chars()
        .map(|ch| if ch == '\r' || ch == '\n' { '_' } else { ch })
        .collect()
}

impl ObjectMarkerPlan {
    fn new(
        exclude_object: bool,
        label_objects: bool,
        flavor: GcodeFlavor,
        ids: impl IntoIterator<Item = String>,
    ) -> Self {
        let ids_sorted: Vec<String> = ids
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Self {
            exclude_object,
            label_objects,
            flavor,
            ids_sorted,
        }
    }

    fn active(&self) -> bool {
        self.label_objects || (self.exclude_object && !matches!(self.flavor, GcodeFlavor::Repetier))
    }

    /// 0-based ordinal assigned by lexicographically sorted unique raw IDs.
    fn ordinal(&self, id: &str) -> usize {
        self.ids_sorted
            .iter()
            .position(|candidate| candidate == id)
            .unwrap_or(0)
    }

    /// Leading definition block emitted once before the first layer/instance
    /// (`GCode::set_object_info` in `GCode.cpp`; Klipper emits one
    /// `EXCLUDE_OBJECT_DEFINE` per object, Marlin/Marlin2/RepRapFirmware the
    /// optional `M486` definition block, Repetier none).
    fn definition_commands(&self) -> Vec<GCodeCommand> {
        let mut commands = Vec::new();
        if !self.exclude_object {
            return commands;
        }
        match self.flavor {
            GcodeFlavor::Klipper => {
                for id in &self.ids_sorted {
                    commands.push(GCodeCommand::Raw {
                        text: format!("EXCLUDE_OBJECT_DEFINE NAME={}", object_firmware_token(id)),
                    });
                }
            }
            GcodeFlavor::Marlin | GcodeFlavor::Marlin2 => {
                for (ordinal, id) in self.ids_sorted.iter().enumerate() {
                    let name = object_firmware_token(id);
                    commands.push(GCodeCommand::Raw {
                        text: format!("M486 S{ordinal}"),
                    });
                    commands.push(GCodeCommand::Raw {
                        text: format!("M486 A{name}"),
                    });
                    commands.push(GCodeCommand::Raw {
                        text: "M486 S-1".to_string(),
                    });
                }
            }
            GcodeFlavor::RepRapFirmware => {
                for (ordinal, id) in self.ids_sorted.iter().enumerate() {
                    let name = object_firmware_token(id);
                    commands.push(GCodeCommand::Raw {
                        text: format!("M486 S{ordinal} A\"{name}\""),
                    });
                    commands.push(GCodeCommand::Raw {
                        text: "M486 S-1".to_string(),
                    });
                }
            }
            GcodeFlavor::Repetier => {}
        }
        commands
    }

    fn start_commands(&self, id: &str) -> Vec<GCodeCommand> {
        let mut commands = Vec::new();
        if self.label_objects {
            commands.push(GCodeCommand::Raw {
                text: format!("; OBJECT_START id={}", sanitize_object_comment_id(id)),
            });
        }
        if self.exclude_object {
            match self.flavor {
                GcodeFlavor::Klipper => commands.push(GCodeCommand::Raw {
                    text: format!("EXCLUDE_OBJECT_START NAME={}", object_firmware_token(id)),
                }),
                GcodeFlavor::Marlin | GcodeFlavor::Marlin2 | GcodeFlavor::RepRapFirmware => {
                    commands.push(GCodeCommand::Raw {
                        text: format!("M486 S{}", self.ordinal(id)),
                    });
                }
                GcodeFlavor::Repetier => {}
            }
        }
        commands
    }

    fn end_commands(&self, id: &str) -> Vec<GCodeCommand> {
        let mut commands = Vec::new();
        if self.label_objects {
            commands.push(GCodeCommand::Raw {
                text: format!("; OBJECT_END id={}", sanitize_object_comment_id(id)),
            });
        }
        if self.exclude_object {
            match self.flavor {
                GcodeFlavor::Klipper => commands.push(GCodeCommand::Raw {
                    text: format!("EXCLUDE_OBJECT_END NAME={}", object_firmware_token(id)),
                }),
                GcodeFlavor::Marlin | GcodeFlavor::Marlin2 | GcodeFlavor::RepRapFirmware => {
                    commands.push(GCodeCommand::Raw {
                        text: "M486 S-1".to_string(),
                    });
                }
                GcodeFlavor::Repetier => {}
            }
        }
        commands
    }
}

/// What one [`DefaultGCodeEmitter::emit_instance`] pass emitted.
///
/// The driver accumulates these across instances (a by-object print's
/// `PrintMetadata::layer_count` is the sum of the per-instance rows); the
/// per-instance walk never touches the print-wide counters itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct InstanceSummary {
    /// Layer rows this instance emitted (one `;LAYER_CHANGE` each).
    emitted_rows: u32,
    /// Highest row Z this instance emitted; `None` when it contributed nothing
    /// (a degenerate instance emits no rows and therefore no lift).
    max_printed_z: Option<f32>,
}

impl GCodeEmitter for DefaultGCodeEmitter {
    fn emit_gcode(&self, layer_irs: &[LayerCollectionIR]) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_gcode_owned(layer_irs.to_vec())
    }

    /// Owning emission: the caller's vector is the mutable working copy, so
    /// cross-layer tool rotation runs in place and the collection is dropped
    /// exactly once (at the end of this call) instead of being cloned here and
    /// dropped again by the caller.
    fn emit_gcode_owned(
        &self,
        layer_irs: Vec<LayerCollectionIR>,
    ) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_owned_reconciled(layer_irs, &[])
    }

    /// Object-aware borrowed emission: the objects drive the by-object branch
    /// (packet 58); the by-layer path ignores them and is byte-identical to
    /// [`Self::emit_gcode`].
    fn emit_gcode_for(
        &self,
        layer_irs: &[LayerCollectionIR],
        objects: &[ObjectMesh],
    ) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_gcode_owned_for(layer_irs.to_vec(), objects)
    }

    /// Object-aware owning emission; the same rotation/drop contract as
    /// [`Self::emit_gcode_owned`].
    fn emit_gcode_owned_for(
        &self,
        layer_irs: Vec<LayerCollectionIR>,
        objects: &[ObjectMesh],
    ) -> Result<GCodeIR, GCodeEmitError> {
        self.emit_owned_reconciled(layer_irs, objects)
    }

    /// Resolved travel feedrate in mm/min for finalization-aware travel inserts.
    fn travel_feedrate_mm_per_min(&self) -> Option<f32> {
        Some(self.feedrate_config.travel_speed * 60.0)
    }

    /// Canonical `GCodeWriter.cpp` first-layer travel speed: layer 0 emits
    /// `initial_layer_travel_speed`, every other layer `travel_speed`.
    fn travel_feedrate_for_layer_mm_per_min(&self, layer_index: u32) -> Option<f32> {
        if layer_index == 0 {
            Some(self.feedrate_config.initial_layer_travel_speed * 60.0)
        } else {
            Some(self.feedrate_config.travel_speed * 60.0)
        }
    }

    fn preview_capture_enabled(&self) -> bool {
        self.capture_preview
    }
}

impl DefaultGCodeEmitter {
    /// Owning emission shared by the borrowed and object-aware entry points.
    ///
    /// Cross-layer tool rotation runs on the caller's vector, then the
    /// collection is dropped exactly once; `objects` is forwarded to the
    /// driver untouched.
    ///
    /// The whole-vector rotation is skipped when the by-object driver will run
    /// instead: that mode rotates each instance's partitioned row set on its own
    /// (`emit_from_reconciled_layers`), which is what resets the rotation carry
    /// per instance. The gate is [`Self::by_object_driver_active`], the same
    /// predicate `emit_from_reconciled_layers` uses to select the driver, over
    /// the same `objects` slice and the same resolved `print_sequence`, so the
    /// two cannot disagree.
    fn emit_owned_reconciled(
        &self,
        mut layer_irs: Vec<LayerCollectionIR>,
        objects: &[ObjectMesh],
    ) -> Result<GCodeIR, GCodeEmitError> {
        if !self.by_object_driver_active(objects)? {
            apply_cross_layer_tool_rotation(&mut layer_irs);
            apply_print_sequence_ordering(&mut layer_irs, &self.resolved_config)?;
        }
        let result = self.emit_from_reconciled_layers(&layer_irs, objects);
        let total_entities: usize = layer_irs.iter().map(|l| l.ordered_entities.len()).sum();
        if layer_irs.len() >= PARALLEL_DROP_MIN_LAYERS
            && total_entities >= PARALLEL_DROP_MIN_ENTITIES
        {
            let chunk_size = layer_irs.len().div_ceil(PARALLEL_DROP_TARGET_CHUNKS).max(1);
            layer_irs.par_chunks_mut(chunk_size).for_each(|chunk| {
                for layer in chunk.iter_mut() {
                    let _ = std::mem::take(layer);
                }
            });
        }
        drop(layer_irs);
        result
    }
}

impl DefaultGCodeEmitter {
    /// Print order for this emission, read once from the resolved config.
    ///
    /// A malformed `print_sequence` or clearance value is a typed
    /// [`GCodeEmitError::Config`] here, never a panic and never a silent
    /// fallback to layer-major emission.
    fn resolved_print_sequence(&self) -> Result<PrintSequence, GCodeEmitError> {
        Ok(self
            .resolved_config
            .sequential_print_config()
            .map_err(|error| GCodeEmitError::Config(error.to_string()))?
            .print_sequence)
    }

    /// `true` when the object-major driver must run: `print_sequence` is
    /// `"by object"` **and** the mesh carries more than one object instance.
    ///
    /// Single-object by-object prints deliberately take the by-layer path: one
    /// instance's rows are the whole collection, so the two orders coincide and
    /// the by-layer stream stays byte-identical (AC-8).
    fn by_object_driver_active(&self, objects: &[ObjectMesh]) -> Result<bool, GCodeEmitError> {
        Ok(self.resolved_print_sequence()? == PrintSequence::ByObject && objects.len() > 1)
    }

    /// The emission walk itself, over already-rotated layers.
    ///
    /// `objects` is `MeshIR.objects` in order, or empty when the caller has no
    /// object list (the trait's `emit_gcode` / `emit_gcode_owned` defaults).
    /// It selects the by-object driver; the by-layer path ignores it and walks
    /// the whole collection once, exactly as before packet 58.
    fn emit_from_reconciled_layers(
        &self,
        layer_irs: &[LayerCollectionIR],
        objects: &[ObjectMesh],
    ) -> Result<GCodeIR, GCodeEmitError> {
        // Fail-closed preflight for `retract_lift_enforce` before any emission
        // (even a layer set with no Z-hop must reject an unknown surface gate).
        self.validate_retract_lift_enforce()?;
        // Fail-closed preflight for `z_hop_types` (packet 23), even on a
        // stream with no Z-hop.
        self.validate_z_hop_types()?;
        // Fail-closed preflight for printer timing/cost keys (P49), even on a
        // stream with no ToolChange.
        self.validate_printer_timing_costs()?;
        // Fail-closed preflight for the seam/scarf/wipe key family (packet 31),
        // even on a stream with no closed loops.
        crate::scarf::SeamScarfConfig::from_resolved_config(&self.resolved_config)
            .map_err(GCodeEmitError::Config)?;
        // Fail-closed preflight for resonance avoidance (packet 28), even on a
        // stream with no OuterWall entities.
        self.resonance_avoidance_config()
            .map_err(GCodeEmitError::Config)?;
        // Print order, read once (packet 58).
        let print_sequence = self.resolved_print_sequence()?;

        // ExtrusionMode opens the stream, so machine_start_gcode can be
        // prepended ahead of it at `PostPass::GCodePostProcess`.
        //
        // It is no longer literally index 0 of the returned `GCodeIR`:
        // `inject_m73` (further down this function) prepends an
        // `M73 P0 R<n>` / `M73 Q0 S<n>` pair to the head, so ExtrusionMode ends
        // up at index 2 whenever M73 is enabled. That is harmless because
        // `machine-gcode-emit` rebuilds the stream rather than splicing into
        // it — `run_gcode_postprocess` emits the resolved start template first,
        // then re-emits every input command in order — so the start block still
        // precedes both the M73 pair and ExtrusionMode. The ordering is pinned
        // by `machine_start_gcode_precedes_m73_and_extrusion_mode` in
        // `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs`;
        // do not reintroduce an index-0 assumption here.
        let estimated_cmds: usize = layer_irs
            .iter()
            .map(|l| {
                let pts: usize = l.ordered_entities.iter().map(|e| e.path.points.len()).sum();
                pts + l.travel_moves.len() + l.retracts.len() + l.annotations.len() + 8
            })
            .sum::<usize>()
            .saturating_add(16);
        let mut commands = Vec::with_capacity(estimated_cmds);
        commands.push(GCodeCommand::ExtrusionMode {
            absolute: !self.relative,
        });

        // Canonical `GCode::print_machine_envelope` sits at the head of the
        // file, before pressure advance and the first layer; `machine-gcode-emit`
        // still prepends `machine_start_gcode` ahead of the whole stream.
        let used_extruders = self.used_physical_extruders(layer_irs);
        commands.extend(self.build_machine_envelope_commands(&used_extruders)?);

        // Print-wide emission state. `current_tool` starts at the physical
        // starting tool (T0): the per-instance layer-boundary reset emits the
        // initial T<n> when the first extrusion needs another tool.
        let mut state = EmitState::new(&self.resolved_config);

        // P35 (ticket 42): static pressure-advance prefix for the initial tool.
        // Canonical `GCode.cpp` writes one PA line at file start for the
        // initial extruder plus one after every toolchange (gated on
        // `enable_pressure_advance.get_at(id)`); the adaptive
        // `resetPreviousPA` arm rides the unimplemented processor, so there
        // is no reset here. `EmitState::new` keeps `current_tool` at 0 (the
        // physical start tool) so the layer-boundary reset still emits the
        // initial T<n>; when the first extrusion needs another tool the head PA
        // duplicates the post-change PA with no extrusion between — harmless.
        //
        // Under the by-object driver the header must name the tool the first
        // **emitted** entity runs on: the first emitting instance's first
        // entity, not the whole print's first row, whose leading entity may
        // belong to a later instance (objects starting on different tools).
        let by_object_driver = print_sequence == PrintSequence::ByObject && objects.len() > 1;

        // Object-run labels / firmware exclusion markers (packet
        // orca-feature-gaps_24). Resolved once so a malformed value is a typed
        // config error, never a silent fallback.
        let exclude_object = self
            .resolved_config
            .exclude_object()
            .map_err(GCodeEmitError::Config)?;
        let gcode_label_objects = self
            .resolved_config
            .gcode_label_objects()
            .map_err(GCodeEmitError::Config)?;
        let gcode_comments = self
            .resolved_config
            .gcode_comments()
            .map_err(GCodeEmitError::Config)?;
        let marker_ids: Vec<String> = if by_object_driver {
            objects
                .iter()
                .map(|object| object.id.clone())
                .collect::<Vec<_>>()
        } else {
            layer_irs
                .iter()
                .flat_map(|layer| {
                    layer
                        .ordered_entities
                        .iter()
                        .map(|entity| entity.region_key.object_id.clone())
                })
                .collect()
        };
        let object_markers =
            ObjectMarkerPlan::new(exclude_object, gcode_label_objects, self.flavor, marker_ids);
        log::debug!(
            "gcode_emit: print_sequence={print_sequence:?} objects={} \
             by_object_driver={by_object_driver}",
            objects.len(),
        );

        // The print's instance ids, in `MeshIR.objects` order. An entity whose
        // `region_key.object_id` is none of these is a plate-level shared
        // entity (see [`SharedEntities`]), and the first object that owns an
        // entity of its own is the instance those shared entities print with
        // (packet 58 review ruling 1).
        let instance_ids: Vec<&str> = objects.iter().map(|object| object.id.as_str()).collect();
        let shared_owner = if by_object_driver {
            first_emitting_instance(layer_irs, &instance_ids)
        } else {
            None
        };

        let initial_tool: u32 = match shared_owner {
            Some((_, first_tool)) => first_tool,
            // By-layer — and an empty by-object print, which emits nothing —
            // keeps the whole print's first entity, unchanged.
            None => layer_irs
                .iter()
                .find_map(|l| l.ordered_entities.first().map(|e| e.tool_index))
                .unwrap_or(0),
        };
        if let Some(pa_cmd) = self.pressure_advance_command_for_tool(initial_tool) {
            commands.push(pa_cmd);
        }

        // Leading object definitions (`GCode::set_object_info` in `GCode.cpp`):
        // sorted Klipper `EXCLUDE_OBJECT_DEFINE` lines, or the Marlin-family
        // `M486` definition block, ahead of the first layer / instance.
        commands.extend(object_markers.definition_commands());

        // Driver seam (packet 58). A by-object print with more than one object
        // walks `objects` in order — one `emit_instance` per object, each over
        // its own partitioned rows — instead of one whole-print pass, and
        // separates two instances with canonical's inter-object transition
        // block (`GCode::_do_export`'s `finished_objects > 0` branch).
        //
        // The per-instance carry resets below are canonical's per-object
        // re-plan (`GCode::_do_export` runs one single-object
        // `GCode::process_layers` pass per instance): `prev_role` so the first
        // entity re-states its `;TYPE:` marker, and `prev_layer_z` /
        // `last_height_delta` so the first row's `;HEIGHT:` is the configured
        // initial layer height rather than a delta across two objects' Z
        // ranges. `current_tool`, `max_printed_z` and the filament counters
        // deliberately carry: the toolchange decision and the print totals are
        // print-wide (the transition block consumes `max_printed_z`).
        let summary = if by_object_driver {
            let mut totals = InstanceSummary::default();
            // The transition's travel target is the incoming instance's
            // world-space XY bounding-box centre (packet 58 divergence 2:
            // canonical's `travel_to(Point(0, 0))` runs *after*
            // `set_origin(instance.shift)`, and OrcaSlicer's 3MF loader
            // recentres each object onto its bbox, so the move lands on the
            // placed instance's centre). This port bakes placement into
            // world-space geometry, so the centre is derived from the placed
            // mesh — cached once per object instead of rescanned per
            // transition.
            let instance_centres: Vec<Option<(f32, f32)>> =
                objects.iter().map(object_world_xy_centre).collect();
            // Canonical's `finished_objects` counter: it gates the transition
            // block, so a degenerate instance (empty partition, skipped below)
            // must arm neither a block nor a marker.
            let mut finished_instances = 0usize;
            // The instance that carries the plate-level shared entities
            // (packet 58 review ruling 1); `None` when no object owns an
            // entity, in which case nothing prints.
            let shared_owner_index = shared_owner.map(|(index, _)| index);
            for (object_index, object) in objects.iter().enumerate() {
                // Shared entities — the merged brim (`"brim"`), skirt
                // (`"__skirt__"`), belt purge tower (`"__belt_purge_tower__"`)
                // and any id no `ObjectMesh` claims — print once, with the
                // first emitting instance, in the row-relative position they
                // hold in the global row. Canonical prints a brim and a skirt
                // per object (`Print::process`'s per-object skirt hard error
                // assumes it; `Brim.cpp::make_brim_ears_auto`'s family); this
                // port's merged entities carry no object identity, so printing
                // them once with the first instance is the faithful reading of
                // what they are. The per-object placement gap is packet
                // `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` plus
                // ticket 197's scope, not a silent drop.
                let mut rows = partition_instance_rows(
                    layer_irs,
                    object.id.as_str(),
                    &instance_ids,
                    if Some(object_index) == shared_owner_index {
                        SharedEntities::Included
                    } else {
                        SharedEntities::Excluded
                    },
                );
                if rows.is_empty() {
                    // A degenerate instance (no kept rows) emits neither the
                    // marker nor a row set.
                    continue;
                }
                // Per-instance rotation: the carry must not reach across the
                // instance boundary (canonical re-plans `ToolOrdering` per
                // object). `emit_owned_reconciled` skipped the whole-vector
                // pass for exactly this mode.
                apply_cross_layer_tool_rotation(&mut rows);

                if finished_instances > 0 {
                    // The incoming instance's first emitted tool decides
                    // retract-vs-toolchange (canonical
                    // `m_writer.need_toolchange(initial_extruder_id)`), and its
                    // placed bbox centre is the travel target. A hand-built
                    // instance whose `ObjectMesh` carries no vertices falls
                    // back to its own row geometry: the partition is non-empty,
                    // so those rows exist.
                    let next_first_tool = rows
                        .first()
                        .and_then(|row| row.ordered_entities.first())
                        .map_or(state.current_tool, |entity| entity.tool_index);
                    let next_start =
                        instance_centres[object_index].or_else(|| rows_xy_centre(&rows));
                    self.emit_inter_object_block(
                        next_first_tool,
                        next_start,
                        &mut commands,
                        &mut state,
                    );
                }

                // PnP-only marker (packet 58 divergence 8): emitted at the
                // start of every non-empty instance, including the first, so
                // marker order is falsifiable. The transition block sits
                // immediately before the incoming instance's marker.
                commands.push(GCodeCommand::Raw {
                    text: format!(";OBJECT:{}", object.id),
                });
                // By-object marker seam: emit the enabled start label / firmware
                // marker immediately AFTER `;OBJECT:<id>` so `machine-gcode-emit`'s
                // `printing_by_object_gcode` splice directly before `;OBJECT:<id>`
                // stays untouched.
                if object_markers.active() {
                    commands.extend(object_markers.start_commands(&object.id));
                }

                state.prev_layer_z = None;
                state.last_height_delta = self.resolved_config.initial_layer_print_height as f32;
                state.prev_role = None;
                state.prev_width = None;

                let instance =
                    self.emit_instance(&rows, &mut commands, &mut state, None, gcode_comments)?;
                if object_markers.active() {
                    commands.extend(object_markers.end_commands(&object.id));
                }
                finished_instances += 1;
                totals.emitted_rows += instance.emitted_rows;
                if let Some(instance_max_z) = instance.max_printed_z {
                    // Running, monotone maximum across instances (canonical
                    // `m_max_layer_z`). The next transition's lift reads it,
                    // so it must be current *inside* the loop, not only after
                    // it.
                    state.max_printed_z = state.max_printed_z.max(instance_max_z);
                    totals.max_printed_z = Some(
                        totals
                            .max_printed_z
                            .map_or(instance_max_z, |max_z| max_z.max(instance_max_z)),
                    );
                }
            }
            totals
        } else {
            self.emit_instance(
                layer_irs,
                &mut commands,
                &mut state,
                Some(&object_markers),
                gcode_comments,
            )?
        };
        state.emitted_layer_count += summary.emitted_rows;
        if let Some(instance_max_z) = summary.max_printed_z {
            state.max_printed_z = state.max_printed_z.max(instance_max_z);
        }

        // Build the dense per-tool filament vector from the accumulated totals.
        state.build_filament_used_mm()?;

        // Estimate print time (packet 169 Step 2). Limits come from the
        // emitter's resolved config (per-field fallback to defaults when the
        // machine-limit keys are absent); per-tool filament diameters come
        // from the tool-config overlays (estimator defaults missing tools
        // to 1.75 mm, the schema default).
        let limits = crate::estimator::EstimatorLimits::from_config(&self.resolved_config);
        let tool_diameters: std::collections::BTreeMap<u32, f32> = self
            .tool_configs
            .iter()
            .map(|(&tool, cfg)| (tool, cfg.filament_diameter))
            .collect();
        let mut gcode_ir = GCodeIR {
            commands,
            metadata: PrintMetadata {
                estimated_print_time_s: 0, // filled from the estimator below
                filament_used_mm: std::mem::take(&mut state.filament_used_mm),
                layer_count: state.emitted_layer_count,
                slicer_version: self.slicer_version.clone(),
            },
            ..Default::default()
        };
        // Belt printers (ticket 10, P2.3): rewrite emitted coordinates
        // through back-transform → remap → machine frame, in upstream's
        // `BeltKinematics::to_machine` order. The `rev_*` offset uses the
        // bed max from the full `bed_shape` polygon (bed frame, pre-shear).
        // `belt_printer = 0` is a no-op. Runs before the estimator, so the
        // time estimate measures the machine-frame motion the firmware runs.
        let belt = self
            .resolved_config
            .belt_config()
            .map_err(|e| GCodeEmitError::Emit(e.to_string()))?;
        if belt.belt_printer {
            // The belt header (upstream BeltGCode::write_belt_header): the GUI
            // preview reads `belt_slice_rotation_angle` outside the config
            // block to switch its belt (designed/raw) view on, and must see it
            // before any start-G-code G92 Z, so it leads the command stream.
            let header = [
                format!("belt_slice_rotation = {}", belt.rotation_axis),
                format!("belt_slice_rotation_angle = {:.1}", belt.rotation_angle),
                format!(
                    "belt_frame_tilt_decouple = {}",
                    u8::from(belt.frame_tilt_decouple)
                ),
                format!("belt_frame_tilt_angle = {:.1}", belt.frame_tilt_angle),
            ];
            gcode_ir.commands.splice(
                0..0,
                header
                    .into_iter()
                    .map(|text| GCodeCommand::Comment { text }),
            );
            let [xmax, ymax] = slicer_ir::belt::bed_max_xy(&self.resolved_config.printable_area);
            slicer_ir::belt::apply_to_gcode(
                &mut gcode_ir,
                &belt,
                [xmax, ymax, f64::from(belt.printable_height)],
            )
            .map_err(GCodeEmitError::Emit)?;
        }
        // IMEX parallel printing (ticket 09, P1.2): emit explicit primary tool,
        // copy/mirror secondary passes with zone transforms, and strip inactive
        // heaters. Runs before the estimator so print time and filament totals
        // include the active secondary heads. `is_imex = false` is a no-op.
        if self.imex_plan.active {
            slicer_ir::imex::apply_imex_to_gcode(&mut gcode_ir, &self.imex_plan);
        }
        let (estimate, mut elapsed) =
            crate::estimator::estimate_print_with_elapsed(&gcode_ir, &limits, &tool_diameters);
        crate::ooze::inject_ooze_preheat(
            &mut gcode_ir.commands,
            &mut elapsed,
            &self.ooze_settings(),
            self.tool_configs.len().max(1),
            self.flavor,
            |tool, on_first| self.active_nozzle_temp_for(tool, on_first),
        );
        if !self.resolved_config.disable_m73 {
            crate::m73::inject_m73(&mut gcode_ir, &elapsed);
        }
        let time_cost = f64::from(self.resolved_config.time_cost.unwrap_or(0.0));
        gcode_ir
            .commands
            .extend(crate::m73::filament_stats_comment_block_with_time_cost(
                &estimate,
                &self.per_tool_filament_densities(),
                &self.filament_costs,
                time_cost,
            ));
        gcode_ir.metadata.estimated_print_time_s = estimate.total_time_s.round() as u32;
        stash_last_emit_estimate((estimate, limits, tool_diameters));
        Ok(gcode_ir)
    }

    /// Dense per-tool filament density (g/cm³) for the stats block.
    ///
    /// ADR-0075 keeps the authored per-filament vector on the tool tier, so each
    /// tool is priced with `tool_configs[t].filament_density`, falling back to
    /// the print-wide scalar. An empty result means no density was authored
    /// anywhere and the `filament used [g]` line is omitted (never a zero-gram
    /// line). A tool with no density of its own contributes `0.0` in its slot,
    /// which canonical prices as zero grams — never another tool's density.
    fn per_tool_filament_densities(&self) -> Vec<f64> {
        let global = self.resolved_config.filament_density;
        let Some(last_tool) = self.tool_configs.keys().next_back().copied() else {
            return global.into_iter().collect();
        };
        let densities: Vec<f64> = (0..=last_tool)
            .map(|tool| {
                self.tool_configs
                    .get(&tool)
                    .and_then(|config| config.filament_density)
                    .or(global)
                    .unwrap_or_default()
            })
            .collect();
        if densities.iter().any(|density| *density > 0.0) {
            densities
        } else {
            Vec::new()
        }
    }

    /// Emit one inter-object transition block (packet 58 step 4).
    ///
    /// Canonical `GCode::_do_export` (`src/libslic3r/GCode.cpp`), the
    /// `finished_objects > 0` branch, in order:
    ///
    /// 1. `m_writer.need_toolchange(initial_extruder_id)` → `set_extruder` when
    ///    the incoming instance starts on another tool, else `GCode::retract`;
    /// 2. `m_writer.travel_to_z(m_max_layer_z + z_hop)` — the hop of the
    ///    **incoming** filament;
    /// 3. `travel_to(Point(0, 0))` in the incoming instance's `set_origin`
    ///    frame, which lands on the placed instance's XY bounding-box centre
    ///    in this port (packet 58 divergence 2);
    /// 4. the incoming instance's first-layer bed and nozzle temperatures and
    ///    the resolved `printing_by_object_gcode` — spliced by
    ///    `machine-gcode-emit` at the `;OBJECT:<id>` marker, not emitted here.
    ///
    /// The `;OBJECT:<id>` marker is *not* part of this block: the driver emits
    /// it at the start of every non-empty instance (packet 58 deviation 2), so
    /// the transition is immediately followed by the incoming instance's
    /// marker.
    fn emit_inter_object_block(
        &self,
        next_first_tool: u32,
        next_start: Option<(f32, f32)>,
        commands: &mut Vec<GCodeCommand>,
        state: &mut EmitState,
    ) {
        // `Custom("Travel")` is what the serializer renders as `G0` and what
        // the role feedrate table maps to `travel_speed`.
        let travel_role = ExtrusionRole::Custom("Travel".to_string());

        if next_first_tool == state.current_tool {
            // Same tool: canonical `GCode::retract()` with the live filament's
            // retraction length.
            //
            // `state.e_position` is deliberately *not* rebased by `length`.
            // The serializer subtracts the length from its own E accumulator
            // (`DefaultGCodeSerializer::serialize_commands_chunk`'s `Retract`
            // arm), and `emit_instance` never mirrors retracts into
            // `e_position` either: its entity retracts are paired with an
            // `Unretract` on the same entity, so the accumulator returns to
            // `e_position`, and a lone retract is restored by the next
            // extrusion's E. This block emits no `Unretract` (canonical puts
            // the matching `GCodeWriter::unretract` before the incoming
            // object's first extrusion, inside its `process_layers` pass), so
            // the incoming instance's first extrusion E restores the retract.
            // Rebasing here would double-count it and leave the whole next
            // instance under-fed by `length`.
            commands.push(GCodeCommand::Retract {
                length: self.retraction_length_for_tool(state.current_tool),
                // Canonical `GCode::retract`'s feedrate is the live filament's
                // `retraction_speed` in mm/s. `GCodeCommand::Retract.speed` is
                // written verbatim as the `F` word (`DefaultGCodeSerializer`'s
                // `serialize_commands_chunk` `Retract` arm, mm/min), so the
                // `× 60` here is the same convention the synthesized
                // prime-tower retracts use (`30 mm/s → F1800`, the measured
                // canonical value). Ticket 191 moves the IR unit to mm/min and
                // must migrate this site with the two prime-tower sites; AC-7
                // pins the serialized `F1800` so a forgetful 191 goes red.
                speed: self.retraction_speed_for_tool(state.current_tool) * 60.0,
                mode: self.effective_retract_mode(slicer_ir::RetractMode::Gcode),
            });
        } else {
            // Different tool: canonical `set_extruder(..., by_object = true)`.
            // The command is a bare `T<n>` here — the serializer emits nothing
            // else around it. Canonical's `retract_for_toolchange`/`unretract`
            // pair around the boundary change is ticket 206
            // (`206-by-object-boundary-toolchange-retract-pair`), and the M624
            // `support_object_skip_flush` mask is ticket 203
            // (`203-by-object-m624-skip-flush-mask`) (`enable_prime_tower` is
            // forced off for by-object prints, so `emit_instance`'s pre-`T<n>`
            // retract synthesis is inactive too).
            let ooze = self.ooze_settings();
            if ooze.enabled {
                if let Some(pre_cmd) = crate::ooze::pre_toolchange_command(
                    self.flavor,
                    state.current_tool,
                    self.tool_extension_i64(state.current_tool, "idle_temperature")
                        .unwrap_or(0),
                    ooze.standby_temperature_delta,
                    self.active_nozzle_temp_for(state.current_tool, true),
                ) {
                    commands.push(pre_cmd);
                }
            }
            commands.push(GCodeCommand::ToolChange {
                // No entity anchors a boundary change.
                after_entity_index: u32::MAX,
                from: state.current_tool,
                to: next_first_tool,
            });
            state.current_tool = next_first_tool;
            if let Some(pa_cmd) = self.pressure_advance_command_for_tool(next_first_tool) {
                commands.push(pa_cmd);
            }
            if ooze.enabled {
                if let Some(post_cmd) = crate::ooze::post_toolchange_command(
                    next_first_tool,
                    self.tool_extension_i64(next_first_tool, "idle_temperature")
                        .unwrap_or(0),
                    ooze.standby_temperature_delta,
                    self.active_nozzle_temp_for(next_first_tool, true),
                ) {
                    commands.push(post_cmd);
                }
            }
        }

        // Lift above everything printed so far. Canonical targets
        // `m_max_layer_z + z_hop.get_at(incoming filament)`; the hop belongs to
        // the **incoming** tool (`next_first_tool`), matching
        // `get_filament_config_index(initial_extruder_id)`. Canonical's second
        // lift from `GCode::travel_to`'s retract-lift path is ticket 205
        // (`205-by-object-boundary-second-lift`).
        commands.push(GCodeCommand::Move {
            x: None,
            y: None,
            z: Some(state.max_printed_z + self.z_hop_for_tool(next_first_tool) + self.z_offset()),
            e: None,
            f: self.resolve_feedrate(&travel_role, 1.0),
            role: travel_role.clone(),
        });

        // Travel to the incoming instance's XY centre. `None` (no placed mesh
        // vertices and no row points) skips the XY move: travelling to
        // `(0, 0)` would cross every other object on the plate.
        if let Some((x, y)) = next_start {
            let (ox, oy) = self.extruder_offset_for_tool(next_first_tool);
            // Inter-object transition is a `travel_to` in the incoming
            // instance's first layer (`on_first_layer()` is true).
            self.emit_travel_acceleration(0, commands, state);
            commands.push(GCodeCommand::Move {
                x: Some(x - ox),
                y: Some(y - oy),
                z: None,
                e: None,
                f: self.travel_feedrate_mm_per_min(),
                role: travel_role,
            });
        }
    }

    /// Canonical `GCode::process_layer`'s `spiral_vase_enable` predicate
    /// (`GCode.cpp`): a layer is eligible when it is a single-layer/support-free
    /// layer above bed adhesion and bottom shells, with at most one perimeter
    /// loop and no fill entities.
    fn spiral_layer_enabled(&self, layer: &LayerCollectionIR) -> bool {
        let layer_id = layer.global_layer_index;
        if layer.ordered_entities.iter().any(|entity| {
            matches!(
                entity.role,
                ExtrusionRole::SupportMaterial
                    | ExtrusionRole::SupportInterface
                    | ExtrusionRole::SupportBaseInterface
                    | ExtrusionRole::WipeTower
                    | ExtrusionRole::PrimeTower
            )
        }) {
            return false;
        }
        let has_brim = layer
            .ordered_entities
            .iter()
            .any(|entity| matches!(entity.role, ExtrusionRole::Brim));
        let skirt_height = match self.resolved_config.extensions.get("skirt_height") {
            Some(ConfigValue::Int(value)) if *value >= 0 => *value as u32,
            Some(ConfigValue::Float(value)) if *value >= 0.0 => *value as u32,
            Some(ConfigValue::String(value)) => value.trim().parse::<u32>().unwrap_or(1),
            _ => 1,
        };
        let mut enable = (layer_id > 0 || !has_brim) && layer_id >= skirt_height;
        if enable {
            if self.resolved_config.bottom_shell_layers > layer_id {
                enable = false;
            }
            let perimeter_count = layer
                .ordered_entities
                .iter()
                .filter(|entity| {
                    matches!(
                        entity.role,
                        ExtrusionRole::OuterWall
                            | ExtrusionRole::InnerWall
                            | ExtrusionRole::ThinWall
                    )
                })
                .count();
            if perimeter_count > 1 {
                enable = false;
            }
            let has_fill = layer.ordered_entities.iter().any(|entity| {
                matches!(
                    entity.role,
                    ExtrusionRole::TopSolidInfill
                        | ExtrusionRole::BottomSolidInfill
                        | ExtrusionRole::InternalSolidInfill
                        | ExtrusionRole::SparseInfill
                        | ExtrusionRole::RaftInfill
                        | ExtrusionRole::BridgeInfill
                        | ExtrusionRole::InternalBridgeInfill
                        | ExtrusionRole::GapFill
                        | ExtrusionRole::Ironing
                )
            });
            if has_fill {
                enable = false;
            }
        }
        enable
    }

    /// Run one instance's layer rows through the per-layer walk.
    ///
    /// `rows` is one instance's row set: the whole reconciled collection on the
    /// by-layer path, or (packet 58 step 3) one object's partitioned rows under
    /// `print_sequence = "by object"`. `commands` receives this instance's
    /// commands; `state` carries the print-wide tool/filament history the walk
    /// reads and updates. The returned [`InstanceSummary`] reports this
    /// instance's contribution; the caller accumulates it across instances.
    fn emit_instance(
        &self,
        rows: &[LayerCollectionIR],
        commands: &mut Vec<GCodeCommand>,
        state: &mut EmitState,
        object_markers: Option<&ObjectMarkerPlan>,
        gcode_comments: bool,
    ) -> Result<InstanceSummary, GCodeEmitError> {
        // Filament cross-sectional area (mm²) for volumetric E, per active
        // tool. Extruded volume is width × layer-height × path-length (mm³);
        // dividing by the filament cross-section converts it to filament length
        // (mm) — the E value. OrcaSlicer: Flow::mm3_per_mm() /
        // (PI * (filament_diameter/2)²), where `filament_diameter` is read per
        // filament (`Extruder::filament_diameter`, `Extruder.cpp`). A
        // multi-material print feeds a different filament on each tool, so the
        // area cannot be computed once for the whole run.
        let filament_area_for = |tool: u32| {
            let diameter = self
                .tool_configs
                .get(&tool)
                .map(|config| config.filament_diameter)
                .unwrap_or(self.resolved_config.filament_diameter);
            let radius = diameter * 0.5;
            (std::f32::consts::PI * radius * radius).max(f32::EPSILON)
        };
        // Tool changes are rare, so the area is recomputed only when the active
        // tool moves rather than on every point.
        let mut filament_area = filament_area_for(0);
        let mut filament_area_tool = 0_u32;

        // Extrusion flow-ratio configuration (`GCode::_extrude`):
        // validated once per instance; malformed authored values fail closed.
        let flow_ratios =
            crate::flow_ratios::FlowRatioConfig::from_resolved_config(&self.resolved_config)
                .map_err(GCodeEmitError::Config)?;
        // Seam/scarf/wipe configuration (packet 31): validated once per
        // instance; malformed values fail closed naming the key.
        let seam_cfg = crate::scarf::SeamScarfConfig::from_resolved_config(&self.resolved_config)
            .map_err(GCodeEmitError::Config)?;
        let nozzle_diameter_mm = self.nozzle_diameter_mm();
        // Per-tool `filament_flow_ratio` cache, resolved lazily for the tools
        // that actually extrude.
        let mut tool_filament_flow_cache: BTreeMap<u32, f64> = BTreeMap::new();

        // Scratch buffers for the simplification pass, reused across this
        // instance's entities.
        let mut dp_keep_buf: Vec<bool> = Vec::new();
        let mut dp_stack_buf: Vec<(usize, usize)> = Vec::new();
        let mut kept_indices_buf: Vec<usize> = Vec::new();

        let mut summary = InstanceSummary::default();

        // Last model-space XY emitted in this instance, used to place the
        // continuity move when a tool change changes the active XY offset.
        let mut last_unshifted_xy: Option<(f32, f32)> = None;
        // Additive Z shift applied to every emitted `Move` Z coordinate
        // (canonical `GCode::change_layer` / `_do_export` `z_offset`).
        let z_offset = self.z_offset();
        // Last extrusion path emitted in the current layer, used as the wipe
        // retrace source (`Wipe::path`). Reset at each layer boundary.
        let mut last_extrusion_path: Vec<(f32, f32)> = Vec::new();

        // Every tool that owns at least one entity in this instance, matching
        // canonical `m_writer.extruders()` as read by `GCode::process_layer`'s
        // first-to-second-layer nozzle & bed temperature transitions.
        let used_tools: BTreeSet<u32> = rows
            .iter()
            .flat_map(|layer| layer.ordered_entities.iter())
            .map(|entity| entity.tool_index)
            .collect();
        // Canonical bed-temperature selection inputs for this instance
        // (`GCode::get_highest_bed_temperature` over the slice-used filaments):
        // the first layer's tools come from the first row's entities; the
        // other-layers tools span every row. The first printing extruder is the
        // first row's first entity's tool.
        let first_layer_used_tools = {
            let mut tools = std::collections::BTreeSet::new();
            if let Some(first_row) = rows.first() {
                for entity in &first_row.ordered_entities {
                    tools.insert(entity.tool_index);
                }
            }
            if tools.is_empty() {
                tools.insert(state.current_tool);
            }
            tools
        };
        let first_layer_extruder_id = rows
            .first()
            .and_then(|row| row.ordered_entities.first())
            .map_or(state.current_tool, |entity| entity.tool_index);
        let first_layer_bed_temp =
            self.resolve_bed_temperature(true, &first_layer_used_tools, first_layer_extruder_id);
        if state.finished_instances == 0 {
            state.last_bed_temperature = if matches!(self.flavor, GcodeFlavor::Klipper) {
                0
            } else {
                first_layer_bed_temp.unwrap_or(0)
            };
        } else if let Some(first_layer_bed_temp) = first_layer_bed_temp {
            // `machine-gcode-emit`'s ByObjectTransition runs the canonical
            // `_print_first_layer_bed_temperature(..., wait = false)` before
            // `;OBJECT:<name>`, so the writer state carries that value into
            // the next instance even under Klipper.
            state.last_bed_temperature = first_layer_bed_temp;
        }
        // Local to the instance: sequential `by object` prints reset canonical
        // `GCode::_do_export`'s `m_second_layer_things_done = false` for every
        // object instance.
        let mut second_layer_things_done = false;
        // Canonical `GCode::process_layer` emits first-layer junction deviation
        // once per first layer per instance.
        let mut first_layer_junction_deviation_emitted = false;
        let plr_mode = self
            .resolved_config
            .enable_power_loss_recovery()
            .map_err(GCodeEmitError::Config)?;
        let ooze = self.ooze_settings();

        // Packet orca-feature-gaps_25: SpiralVase post-stage. Constructed once
        // per instance, seeded with the original input-E cursor and the already
        // emitted output-E accumulator so by-object instances remain
        // serializable in relative E mode.
        let spiral_config = self
            .resolved_config
            .spiral_vase_config()
            .map_err(GCodeEmitError::Config)?;
        let spiral_mode_enabled = spiral_config.enabled;
        // `enable_arc_fitting`: the pre-emission D-P pass must not coarsen a
        // path beyond the arc fitter's `resolution` tolerance, otherwise a
        // tightened `resolution` (e.g. 0.002 mm) would be flattened by the
        // per-role `gcode_resolution` (0.0125 mm) before the fitter ever sees
        // the finer contour. `tolerance_for_role` itself stays unchanged (AC-N2).
        let arc_enabled_instance =
            self.resolved_config.enable_arc_fitting() && !spiral_mode_enabled;
        let arc_resolution_mm = f64::from(self.resolved_config.resolution())
            .max(f64::from(slicer_ir::RESOLUTION_FLOOR_MM));
        let mut spiral = if spiral_config.enabled {
            Some(
                SpiralVase::new(spiral_config, self.resolved_config.resolution())
                    .with_e_origin(state.e_position as f64, emitted_e_accumulator(commands)),
            )
        } else {
            None
        };
        let last_emitting_index = rows.iter().rposition(|layer| {
            !layer.ordered_entities.is_empty()
                || !layer.travel_moves.is_empty()
                || !layer.retracts.is_empty()
                || !layer.tool_changes.is_empty()
                || !layer.z_hops.is_empty()
        });

        // Walk layers in order (already Z-sorted by LayerFinalization)
        for (row_index, layer) in rows.iter().enumerate() {
            let layer_z = layer.z;

            // Skip layers that produce no g-code moves (no extrusion entities,
            // travel moves, retracts, tool changes, or Z-hops). A `;LAYER_CHANGE`
            // emitted with no following move leaves a gap in the viewer's
            // layer_id sequence: libvgcode's Layers::update only opens a new
            // layer when `vertex.layer_id == m_items.size()`, so every layer
            // after the gap collapses into the last real layer and becomes
            // invisible in OrcaSlicer's g-code preview. Annotations/comments
            // alone do not create vertices, so a move-less layer is dropped
            // entirely (matching OrcaSlicer, which never emits empty layers).
            let has_output = !layer.ordered_entities.is_empty()
                || !layer.travel_moves.is_empty()
                || !layer.retracts.is_empty()
                || !layer.tool_changes.is_empty()
                || !layer.z_hops.is_empty();
            if !has_output {
                continue;
            }
            summary.emitted_rows += 1;
            let is_bottom_layer = layer.global_layer_index == 0 || summary.emitted_rows == 1;
            summary.max_printed_z = Some(
                summary
                    .max_printed_z
                    .map_or(layer_z, |max_z| max_z.max(layer_z)),
            );
            let spiral_layer_start = spiral.as_ref().map(|_| commands.len());

            // Emit Orca layer-change headers BEFORE the first Move of this layer
            // Insert ;LAYER_CHANGE, ;Z:{z}, ;HEIGHT:{h} before the first command
            // Note: push bare text; serializer adds "; " prefix for regular comments.
            // Orca header lines are output via Raw so they go through verbatim.
            let previous_layer_z = state.prev_layer_z;
            let height_delta = if let Some(prev_z) = previous_layer_z {
                layer_z - prev_z
            } else {
                state.last_height_delta
            };
            if previous_layer_z.is_some() {
                state.last_height_delta = height_delta;
            }
            state.prev_layer_z = Some(layer_z);
            // Wipe retrace source is per-layer: a layer with no prior extrusion
            // must emit no wipe move even when `wipe` is enabled.
            last_extrusion_path.clear();
            // Packet 31: canonical `m_enable_loop_clipping = !spiral_vase_enable`
            // and `!m_config.spiral_mode` gate the seam transforms on spiral
            // vase layers.
            let spiral_mode_layer = spiral_mode_enabled && self.spiral_layer_enabled(layer);
            // Printed-prefix support for `wipe_inward`, scoped per region and
            // reset each layer (canonical `extrude_perimeters`).
            let mut wipe_support_by_region: HashMap<u64, crate::scarf::WipeInwardSupport> =
                HashMap::new();
            // Region perimeter polylines for `wipe_before_external_loop`'s
            // touching-line test (`region_perimeters`).
            let mut region_perimeters_by_region: HashMap<u64, Vec<Vec<(f64, f64)>>> =
                HashMap::new();
            for perimeter_entity in &layer.ordered_entities {
                if matches!(
                    perimeter_entity.path.role,
                    ExtrusionRole::OuterWall | ExtrusionRole::InnerWall | ExtrusionRole::ThinWall
                ) && perimeter_entity.path.points.len() >= 2
                {
                    region_perimeters_by_region
                        .entry(perimeter_entity.region_key.region_id)
                        .or_default()
                        .push(
                            perimeter_entity
                                .path
                                .points
                                .iter()
                                .map(|p| (f64::from(p.x), f64::from(p.y)))
                                .collect(),
                        );
                }
            }

            commands.push(GCodeCommand::Raw {
                text: ";LAYER_CHANGE".to_string(),
            });
            // `;Z:` stays unshifted: canonical `layer_z` placeholder subtracts
            // `z_offset`, while every emitted `Move` Z adds it.
            commands.push(GCodeCommand::Raw {
                text: format!(";Z:{}", format_xyz(layer_z, self.gcode_xy_decimals)),
            });
            commands.push(GCodeCommand::Raw {
                text: format!(
                    ";HEIGHT:{}",
                    format_xyz(height_delta, self.gcode_xy_decimals)
                ),
            });

            // Canonical `GCode::change_layer`: on a Z-changing layer transition
            // (the `z_offset` added to both sides cancels), retract with the
            // active tool's retraction length/speed when
            // `retract_when_changing_layer` is enabled.
            if let Some(prev_z) = previous_layer_z {
                if layer_z != prev_z
                    && self.retract_when_changing_layer_for_tool(state.current_tool)
                {
                    commands.push(GCodeCommand::Retract {
                        length: self.retraction_length_for_tool(state.current_tool),
                        speed: self.retraction_speed_for_tool(state.current_tool) * 60.0,
                        mode: self.effective_retract_mode(slicer_ir::RetractMode::Gcode),
                    });
                }
            }

            // Canonical `GCode::process_layer` first-layer junction deviation:
            // Marlin2 only, once on the first emitted layer, independent of the
            // `default_jerk` master gate. The single-owner
            // `GcodeFlavor::set_junction_deviation` clamps against
            // `machine_max_junction_deviation.normal` (absent = 0, emits
            // nothing).
            if layer.global_layer_index == 0 && !first_layer_junction_deviation_emitted {
                first_layer_junction_deviation_emitted = true;
                let (jerk, _, _) = self.jerk_motion_for_tool(state.current_tool)?;
                let max_jd = self
                    .resolved_config
                    .machine_max_junction_deviation()
                    .map_err(GCodeEmitError::Config)?
                    .map_or(0.0, |pair| pair.normal);
                if let Some(text) = self
                    .flavor
                    .set_junction_deviation(jerk.default_junction_deviation, max_jd)
                {
                    commands.push(GCodeCommand::Raw {
                        text: text.trim_end_matches(['\n', '\r']).to_string(),
                    });
                }
            }

            // Canonical `GCode::process_layer`: once per object instance, on
            // the second emitted layer, emit the other-layer nozzle temperature
            // transition for every used extruder whose other-layer temperature
            // is positive and differs from the initial-layer temperature, and
            // emit the other-layer bed temperature transition when the writer
            // state differs (de-dupe by equality).
            if summary.emitted_rows == 2 && !second_layer_things_done {
                // Canonical `GCode::process_layer`: power-loss recovery
                // transition runs at the start of the second layer, ahead of
                // the nozzle/bed temperature transition.
                if let Some(text) = self.flavor.enable_power_loss_recovery(plr_mode) {
                    commands.push(GCodeCommand::Raw {
                        text: text.trim_end_matches(['\n', '\r']).to_string(),
                    });
                }
                for &tool in &used_tools {
                    // Canonical `GCode::process_layer` skips non-current
                    // extruders in the 1st-to-2nd-layer transition when ooze
                    // prevention is enabled.
                    if ooze.enabled && tool != state.current_tool {
                        continue;
                    }
                    if let (Some(temp), Some(init_temp)) = (
                        self.tool_extension_i64(tool, "nozzle_temperature"),
                        self.tool_extension_i64(tool, "nozzle_temperature_initial_layer"),
                    ) {
                        if temp > 0 && temp != init_temp {
                            commands.push(GCodeCommand::Temperature {
                                tool,
                                celsius: temp as f32,
                                wait: false,
                            });
                        }
                    }
                }
                let layer_first_extruder_id = layer
                    .ordered_entities
                    .first()
                    .map_or(first_layer_extruder_id, |entity| entity.tool_index);
                if let Some(bed_temp) =
                    self.resolve_bed_temperature(false, &used_tools, layer_first_extruder_id)
                {
                    if bed_temp != state.last_bed_temperature {
                        commands.push(GCodeCommand::Raw {
                            text: format!("M140 S{bed_temp} ; set bed temperature"),
                        });
                        state.last_bed_temperature = bed_temp;
                    }
                }
                second_layer_things_done = true;
            }

            // Cross-layer tool reset: path-optimization-default only records
            // intra-layer tool transitions, so layer N+1's first cluster
            // inherits whatever tool layer N ended on. Without this reset,
            // unpainted (T0) body extrusions are silently emitted under the
            // last painted tool of the previous layer. Each ordered entity's
            // `tool_index` is its required tool (a first-class field since the
            // region_id↔tool split; see layer_executor::assemble_ordered_entities
            // and path-optimization-default::tool_index_of). Emit a tool change
            // before the first entity whenever it differs from `current_tool`.
            if let Some(first_entity) = layer.ordered_entities.first() {
                let required_tool = first_entity.tool_index;
                if required_tool != state.current_tool {
                    // Synthesize the pre-T<n> retract for layer-boundary tool
                    // changes too (the entity-loop synth at the bottom of this
                    // function only handles intra-layer tool changes recorded
                    // in `layer.tool_changes`; the layer-boundary one here is
                    // emitted via a separate path). See packet 58 tool-rotation
                    // scheduling contract follow-up (i).
                    let on_first_layer = summary.emitted_rows == 1;
                    if self.resolved_config.enable_prime_tower {
                        commands.push(GCodeCommand::Retract {
                            // Retract the outgoing tool's filament by its
                            // canonical toolchange length (`retract_for_toolchange`).
                            length: self.retract_length_toolchange_for_tool(state.current_tool),
                            speed: 2400.0,
                            mode: self.effective_retract_mode(slicer_ir::RetractMode::Gcode),
                        });
                    }
                    self.push_pre_toolchange_tower_travel(
                        layer.global_layer_index,
                        commands,
                        state,
                    );
                    if ooze.enabled {
                        if let Some(pre_cmd) = crate::ooze::pre_toolchange_command(
                            self.flavor,
                            state.current_tool,
                            self.tool_extension_i64(state.current_tool, "idle_temperature")
                                .unwrap_or(0),
                            ooze.standby_temperature_delta,
                            self.active_nozzle_temp_for(state.current_tool, on_first_layer),
                        ) {
                            commands.push(pre_cmd);
                        }
                    }
                    commands.push(GCodeCommand::ToolChange {
                        after_entity_index: u32::MAX,
                        from: state.current_tool,
                        to: required_tool,
                    });
                    state.pending_toolchange_restart = true;
                    self.push_toolchange_continuity_move(
                        state.current_tool,
                        required_tool,
                        last_unshifted_xy,
                        layer.global_layer_index,
                        commands,
                        state,
                    );
                    state.current_tool = required_tool;
                    if let Some(pa_cmd) = self.pressure_advance_command_for_tool(required_tool) {
                        commands.push(pa_cmd);
                    }
                    if ooze.enabled {
                        if let Some(post_cmd) = crate::ooze::post_toolchange_command(
                            required_tool,
                            self.tool_extension_i64(required_tool, "idle_temperature")
                                .unwrap_or(0),
                            ooze.standby_temperature_delta,
                            self.active_nozzle_temp_for(required_tool, on_first_layer),
                        ) {
                            commands.push(post_cmd);
                        }
                    }
                }
            }

            // Build lookup maps for tool_changes and z_hops by after_entity_index.
            // Value is (tc_index_in_layer, &ToolChange) so the guard can report
            // the 0-based tool_change_index for GCodeEmitError::MissingToolchangePurge.
            let tool_changes: HashMap<u32, (u32, &_)> = layer
                .tool_changes
                .iter()
                .enumerate()
                .map(|(i, tc)| (tc.after_entity_index, (i as u32, tc)))
                .collect();
            let z_hops: HashMap<u32, &_> = layer
                .z_hops
                .iter()
                .map(|zh| (zh.after_entity_index, zh))
                .collect();
            // retracts: per entity index, collect all in order (Retract entries first, Unretract entries last)
            let mut retracts_by_entity: std::collections::HashMap<
                u32,
                Vec<&slicer_ir::TravelRetract>,
            > = std::collections::HashMap::new();
            for r in &layer.retracts {
                retracts_by_entity
                    .entry(r.after_entity_index)
                    .or_default()
                    .push(r);
            }
            // travel_moves: per entity_id, collect all in order
            let mut travel_moves_by_entity: std::collections::HashMap<
                u64,
                Vec<&slicer_ir::TravelMove>,
            > = std::collections::HashMap::new();
            for tm in &layer.travel_moves {
                travel_moves_by_entity
                    .entry(tm.entity_id)
                    .or_default()
                    .push(tm);
            }
            // speed_profiles: per entity_id, at most one row per layer. An absent
            // entry means the entity carries no per-point profile and every point
            // falls back to the uniform whole-entity `path.speed_factor`.
            let speed_profiles_by_entity: std::collections::HashMap<u64, &Vec<f32>> = layer
                .speed_profiles
                .iter()
                .map(|sp| (sp.entity_id, &sp.factors))
                .collect();
            // point_annotations: entity_id -> annotations in push order
            // (ADR-0080). Absent entity id means no mid-path annotations.
            let mut point_annotations_by_entity: std::collections::HashMap<
                u64,
                Vec<&slicer_ir::EntityPointAnnotation>,
            > = std::collections::HashMap::new();
            if !layer.point_annotations.is_empty() {
                for point_annotation in &layer.point_annotations {
                    point_annotations_by_entity
                        .entry(point_annotation.entity_id)
                        .or_default()
                        .push(point_annotation);
                }
            }
            let entity_count = layer.ordered_entities.len() as u32;
            let mut annotations_by_entity: std::collections::HashMap<
                u32,
                Vec<&slicer_ir::LayerAnnotation>,
            > = std::collections::HashMap::new();
            let mut trailing_annotations: Vec<&slicer_ir::LayerAnnotation> = Vec::new();
            if !layer.annotations.is_empty() {
                for ann in &layer.annotations {
                    if ann.after_entity_index < entity_count {
                        annotations_by_entity
                            .entry(ann.after_entity_index)
                            .or_default()
                            .push(ann);
                    } else {
                        trailing_annotations.push(ann);
                    }
                }
            }

            // Process each entity
            let mut seen_entity_ids: std::collections::HashSet<u64> =
                std::collections::HashSet::new();
            // By-layer object-run tracking (packet orca-feature-gaps_24): runs
            // key on contiguous `PrintEntity.region_key.object_id` runs and
            // never cross layer boundaries. By-object emission passes `None`
            // here and brackets each instance at the `;OBJECT:<id>` seam.
            let mut active_object_id: Option<String> = None;
            for (entity_idx, entity) in layer.ordered_entities.iter().enumerate() {
                let entity_idx = entity_idx as u32;
                let points = &entity.path.points;
                let role = &entity.path.role;
                // Canonical `GCode::extrude_loop` small-perimeter override: a
                // pure per-entity decision over role, closed-ness, planar loop
                // length, the threshold and the live outer-wall speed. Applied
                // as a replacement over the blended role base at the per-move
                // `resolve_extrusion_feedrate` seam.
                let small_perimeter_override = small_perimeter_f(
                    role,
                    points,
                    entity.path.is_closed(),
                    self.resolved_config.small_perimeter_threshold(),
                    self.resolved_config.small_perimeter_speed(),
                    self.feedrate_config.outer_wall_speed,
                );
                // Producer-guaranteed footprint paths (ADR-0062/0063) bypass
                // every flow-ratio multiplier and SAFC adjustment.
                let flow_ratios_bypassed = entity.path.order_lock.is_some();

                // `entity_id` must be unique within a layer: `LayerEntityIdGen`
                // assigns monotonic ids in production, and the side-data
                // lookups below (`speed_profiles_by_entity`, travel moves) key
                // on it — a duplicate silently aliases one entity's profile
                // onto another. A fixture sweep once collapsed two entities
                // onto the same id and only surfaced as a lost distinct
                // feedrate (packet 185 review). The typed error is the
                // boundary (packet 09, INV-05): the layer is rejected rather
                // than emitting aliased side data.
                if !seen_entity_ids.insert(entity.entity_id) {
                    return Err(GCodeEmitError::DuplicateEntityId {
                        layer_index: layer.global_layer_index,
                        entity_id: entity.entity_id,
                    });
                }

                // By-layer object-run boundary: close the previous run and open
                // the next before this entity's `;TYPE:` / moves. Labels and
                // firmware markers are independent.
                if let Some(plan) = object_markers {
                    if plan.active() {
                        let object_id = entity.region_key.object_id.as_str();
                        if active_object_id.as_deref() != Some(object_id) {
                            if let Some(previous) = active_object_id.take() {
                                commands.extend(plan.end_commands(&previous));
                            }
                            commands.extend(plan.start_commands(object_id));
                            active_object_id = Some(object_id.to_string());
                        }
                    }
                }

                // Defensive: wall loops are emitted with an explicit closing
                // repeat (OrcaSlicer convention, see ExtrusionPath3D::is_closed).
                // A wall reaching here without closure means a wall mutator
                // (seam-placer, fuzzy-skin, or future smoothificator) dropped
                // the closing repeat — the emitted G-code will be visibly
                // unclosed. Log and continue (no close synthesis: a synthesised
                // closing edge would skip fuzzy-skin perturbation, creating a
                // worse, asymmetric defect).
                // `ExtrusionRole::is_loop()` covers OuterWall, InnerWall,
                // ThinWall, and Skirt. Adding new closed-loop roles only
                // requires updating the IR helper; the emitter picks it up.
                if role.is_loop() && points.len() >= 2 && !entity.path.is_closed() {
                    log::warn!(
                        "gcode_emit: loop entity at layer Z={} entity_idx={} \
                         role={:?} is not closed (first={:?} last={:?}); \
                         emitted G-code will be missing the closing edge.",
                        layer.z,
                        entity_idx,
                        role,
                        points.first().map(|p| (p.x, p.y)),
                        points.last().map(|p| (p.x, p.y)),
                    );
                }

                // Emit ;TYPE: comment when role changes from previous entity
                let role_changed = state
                    .prev_role
                    .as_ref()
                    .is_none_or(|prev| !role_equals(prev, role));
                if role_changed {
                    commands.push(GCodeCommand::Raw {
                        text: compat::type_label(self.compat_profile, role),
                    });
                }
                state.prev_role = Some(role.clone());

                // Canonical `GCode::_extrude` (`GCode.cpp`): emit `;WIDTH:<w>`
                // when extrusion width changes so OrcaSlicer's G-code viewer
                // (`GCodeProcessor` `ETags::Width`) renders low-flow roles like
                // Ironing at their true nozzle width instead of deriving a
                // hairline width from ΔE.
                let is_travel_role = matches!(role, ExtrusionRole::Custom(s) if s == "Travel");
                if !is_travel_role {
                    if let Some(entity_width) = points
                        .first()
                        .map(|p| p.width)
                        .filter(|w| w.is_finite() && *w > 0.0)
                    {
                        let width_changed = state
                            .prev_width
                            .is_none_or(|prev| (prev - entity_width).abs() > 1e-4);
                        if width_changed {
                            commands.push(GCodeCommand::Raw {
                                text: format!(
                                    ";WIDTH:{}",
                                    format_xyz(entity_width, self.gcode_xy_decimals)
                                ),
                            });
                            state.prev_width = Some(entity_width);
                        }
                    }
                }

                // Canonical `GCode::_extrude`: role-gated print acceleration
                // after the `;TYPE:` label and before the entity's moves.
                self.emit_print_acceleration(
                    layer.global_layer_index,
                    role,
                    points,
                    commands,
                    state,
                );

                // Per-point speed factors for this entity, if any.
                let profile = speed_profiles_by_entity.get(&entity.entity_id).copied();
                // Mid-path annotations for this entity, in push order (ADR-0080).
                let point_annotations: &[&slicer_ir::EntityPointAnnotation] =
                    point_annotations_by_entity
                        .get(&entity.entity_id)
                        .map(|annotations| annotations.as_slice())
                        .unwrap_or(&[]);
                let is_travel = matches!(role, ExtrusionRole::Custom(s) if s == "Travel");
                // `enable_arc_fitting`: coalesce contiguous constant-Z
                // extrusion segments into G2/G3 Raw commands. Disabled by
                // `spiral_mode`, travel moves, `order_lock` entities (ADR-0063
                // self-clipping), and annotated entities (annotations pin
                // intermediate vertices). E is still computed per segment below
                // so budget/filament accounting is untouched.
                let arc_fitting_allowed = arc_enabled_instance
                    && entity.path.order_lock.is_none()
                    && !is_travel
                    && point_annotations.is_empty();

                // Apply per-role polyline simplification (D-P + min-segment)
                // directly over `&[Point3WithWidth]` using reusable scratch buffers.
                let role_tol = tolerance_for_role(role, &self.resolved_config);
                let tol = if arc_fitting_allowed {
                    role_tol.min(arc_resolution_mm as f32)
                } else {
                    role_tol
                };
                if entity.path.order_lock.is_some() || points.len() < 2 {
                    kept_indices_buf.clear();
                    kept_indices_buf.extend(0..points.len());
                } else {
                    simplify_and_prune_indices(
                        points,
                        tol,
                        self.resolved_config.min_segment_length,
                        is_travel,
                        &mut dp_keep_buf,
                        &mut dp_stack_buf,
                        &mut kept_indices_buf,
                    );
                }

                // Canonical `GCode::_extrude` per-entity XY jerk, resolved for
                // the active tool's physical extruder and emitted before the
                // entity's first extrusion move.
                if !kept_indices_buf.is_empty() {
                    let (jerk_cfg, max_jerk_x, max_jerk_y) =
                        self.jerk_motion_for_tool(state.current_tool)?;
                    let jerk = select_print_jerk(&jerk_cfg, role, layer.global_layer_index == 0);
                    self.emit_jerk_change(jerk, max_jerk_x, max_jerk_y, state, commands);
                }

                // Roll-forward emission: before each kept Move at original
                // point index k, emit (in push order) every annotation whose
                // point_index lies in (previous kept index, k]; the previous
                // kept index starts at -1 so index 0 lands before the first
                // move. Annotations past the last kept index flush after the
                // entity's last move, before the after-entity block.
                let mut previous_kept_index: i64 = -1;

                // Packet 31 seam/scarf/wipe loop plan. `order_lock` paths
                // (ADR-0062/0063) and spiral-vase layers bypass every seam
                // transform; open paths and non-loop roles are left untouched.
                let seam_transforms_active = entity.path.order_lock.is_none()
                    && role.is_loop()
                    && entity.path.is_closed()
                    && points.len() >= 2
                    && !spiral_mode_layer;
                let loop_vertices: Vec<crate::scarf::LoopVertex> = kept_indices_buf
                    .iter()
                    .filter_map(|&i| {
                        points.get(i).map(|p| crate::scarf::LoopVertex {
                            point: *p,
                            original_index: i,
                        })
                    })
                    .collect();
                let emit_vertices: Vec<crate::scarf::EmitVertex>;
                let mut base_loop_points: Vec<slicer_ir::Point3WithWidth> = Vec::new();
                let loop_xy: Vec<(f32, f32)>;
                if seam_transforms_active {
                    let first_width = loop_vertices
                        .first()
                        .map(|v| f64::from(v.point.width))
                        .filter(|width| *width > 0.0)
                        .unwrap_or(nozzle_diameter_mm);
                    let area = crate::scarf::signed_area_2d(
                        &loop_vertices.iter().map(|v| v.point).collect::<Vec<_>>(),
                    );
                    let is_hole = area < 0.0;
                    // AC-3 gate: `external` ramps outer contours only; `all`
                    // ramps contours and holes, and adds InnerWall only when
                    // `seam_slope_inner_walls` is enabled.
                    let role_and_type_eligible = match role {
                        ExtrusionRole::OuterWall => match seam_cfg.seam_slope_type {
                            crate::scarf::SeamSlopeType::None => false,
                            crate::scarf::SeamSlopeType::External => !is_hole,
                            crate::scarf::SeamSlopeType::All => true,
                        },
                        ExtrusionRole::InnerWall => {
                            matches!(seam_cfg.seam_slope_type, crate::scarf::SeamSlopeType::All)
                                && seam_cfg.seam_slope_inner_walls
                        }
                        _ => false,
                    };
                    let mut enable_seam_slope = role_and_type_eligible
                        && !spiral_mode_enabled
                        && layer.global_layer_index > 0;
                    if enable_seam_slope && seam_cfg.seam_slope_conditional {
                        let loop_points: Vec<slicer_ir::Point3WithWidth> =
                            loop_vertices.iter().map(|v| v.point).collect();
                        let angle_rad = seam_cfg.scarf_angle_threshold_deg.to_radians();
                        let not_smooth = !crate::scarf::loop_is_smooth(
                            &loop_points,
                            angle_rad,
                            nozzle_diameter_mm,
                        );
                        let overhanging = seam_cfg.scarf_overhang_threshold_pct > 0.0
                            && crate::scarf::overhang_exceeds_threshold(
                                &loop_points,
                                first_width,
                                seam_cfg.scarf_overhang_threshold_pct,
                            );
                        if not_smooth || overhanging {
                            enable_seam_slope = false;
                        }
                    }
                    if enable_seam_slope {
                        emit_vertices = crate::scarf::build_sloped_loop(
                            &loop_vertices,
                            role,
                            seam_cfg.seam_gap_mm,
                            &seam_cfg,
                            f64::from(height_delta),
                        );
                        base_loop_points = loop_vertices.iter().map(|v| v.point).collect();
                    } else {
                        let clipped =
                            crate::scarf::clip_loop_end_mm(&loop_vertices, seam_cfg.seam_gap_mm);
                        base_loop_points = clipped.iter().map(|v| v.point).collect();
                        emit_vertices = clipped
                            .into_iter()
                            .map(crate::scarf::EmitVertex::flat)
                            .collect();
                    }
                    loop_xy = emit_vertices
                        .iter()
                        .map(|v| (v.point.x, v.point.y))
                        .collect();
                } else {
                    emit_vertices = kept_indices_buf
                        .iter()
                        .filter_map(|&i| {
                            points.get(i).map(|p| crate::scarf::EmitVertex {
                                point: *p,
                                original_index: i,
                                sloped: false,
                                zero_e: false,
                                e_ratio: 1.0,
                                z_ratio: None,
                            })
                        })
                        .collect();
                    loop_xy = emit_vertices
                        .iter()
                        .map(|v| (v.point.x, v.point.y))
                        .collect();
                }

                let mut suppress_retract_wipe = false;

                // Canonical `GCode::extrude_loop` `wipe_before_external_loop`
                // zero-extrusion inward lead-in before the loop's first move.
                if seam_transforms_active
                    && seam_cfg.wipe_before_external_loop
                    && matches!(role, ExtrusionRole::OuterWall)
                    && !base_loop_points.is_empty()
                    && !emit_vertices.is_empty()
                {
                    let region_polylines = region_perimeters_by_region
                        .get(&entity.region_key.region_id)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    if region_polylines.len() > 1 {
                        let width_front = f64::from(base_loop_points[0].width);
                        if let Some((pt_x, pt_y)) = crate::scarf::wipe_before_external_loop_point(
                            &base_loop_points,
                            width_front,
                            nozzle_diameter_mm,
                            region_polylines,
                        ) {
                            let active_tool = state.current_tool;
                            let tool_filament_flow_ratio =
                                match tool_filament_flow_cache.get(&active_tool) {
                                    Some(value) => *value,
                                    None => {
                                        let value = flow_ratios
                                            .filament_flow_ratio_for_tool(
                                                self.tool_configs.get(&active_tool),
                                            )
                                            .map_err(GCodeEmitError::Config)?;
                                        tool_filament_flow_cache.insert(active_tool, value);
                                        value
                                    }
                                };
                            let lead_flow = flow_ratios.effective_flow_factor(
                                f64::from(base_loop_points[0].flow_factor),
                                role,
                                tool_filament_flow_ratio,
                                base_loop_points[0].overhang_quartile.is_some(),
                                layer.global_layer_index == 0,
                                0.0,
                            ) as f32;
                            let feedrate = self.resolve_extrusion_feedrate(
                                role,
                                active_tool,
                                layer.global_layer_index,
                                entity.path.speed_factor,
                                base_loop_points[0].width,
                                height_delta,
                                lead_flow,
                                small_perimeter_override,
                                None,
                            )?;
                            let (offset_x, offset_y) = self.extruder_offset_for_tool(active_tool);
                            commands.push(GCodeCommand::Move {
                                x: Some(pt_x as f32 - offset_x),
                                y: Some(pt_y as f32 - offset_y),
                                z: Some(layer_z + z_offset),
                                e: None,
                                f: Some(feedrate),
                                role: role.clone(),
                            });
                            last_unshifted_xy = Some((pt_x as f32, pt_y as f32));
                        }
                    }
                }

                let mut arc_run: Option<ArcRun> = None;
                // Last emitted point in emitted coordinates + E cursor at that
                // point: `(x, y, z, e_abs)`.
                let mut prev_emitted: Option<(f32, f32, f32, f32)> = None;

                // Emit Move commands for each planned vertex.
                let mut prev_point: Option<slicer_ir::Point3WithWidth> = None;
                let mut verbose_comment_emitted = false;
                for vertex in &emit_vertices {
                    let original_index = vertex.original_index;
                    for point_annotation in point_annotations {
                        let point_index = i64::from(point_annotation.point_index);
                        if point_index > previous_kept_index && point_index <= original_index as i64
                        {
                            match &point_annotation.kind {
                                LayerAnnotationKind::Comment(text) => {
                                    commands.push(GCodeCommand::Comment { text: text.clone() });
                                }
                                LayerAnnotationKind::Raw(text) => {
                                    commands.push(GCodeCommand::Raw { text: text.clone() });
                                }
                            }
                        }
                    }
                    let point = &vertex.point;
                    // Calculate extrusion (E) based on travel distance and width
                    let active_tool = state.current_tool;
                    if active_tool != filament_area_tool {
                        filament_area = filament_area_for(active_tool);
                        filament_area_tool = active_tool;
                    }
                    let (distance, has_previous_point) = if let Some(prev) = prev_point {
                        let dx = point.x - prev.x;
                        let dy = point.y - prev.y;
                        if vertex.sloped {
                            // Canonical sloped `_extrude` measures `d_xy` in 2D
                            // XY (the Polyline3 ramp carries no Z), so the
                            // Z-ramp length never double-counts into E.
                            ((dx * dx + dy * dy).sqrt(), true)
                        } else {
                            // Calculate 3D distance
                            let dz = point.z - prev.z;
                            ((dx * dx + dy * dy + dz * dz).sqrt(), true)
                        }
                    } else {
                        (0.0, false)
                    };
                    // Effective flow factor: the per-point `flow_factor`
                    // multiplied by the canonical `GCode::_extrude` role ratio
                    // chain (print × filament × role × first-layer), the SAFC
                    // segment compensation, and the sloped scarf flow branch.
                    // Locked paths keep the producer's `flow_factor` untouched.
                    let effective_flow_factor = if flow_ratios_bypassed {
                        point.flow_factor
                    } else {
                        let tool_filament_flow_ratio =
                            match tool_filament_flow_cache.get(&active_tool) {
                                Some(value) => *value,
                                None => {
                                    let value = flow_ratios
                                        .filament_flow_ratio_for_tool(
                                            self.tool_configs.get(&active_tool),
                                        )
                                        .map_err(GCodeEmitError::Config)?;
                                    tool_filament_flow_cache.insert(active_tool, value);
                                    value
                                }
                            };
                        let effective = flow_ratios.effective_flow_factor(
                            f64::from(point.flow_factor),
                            role,
                            tool_filament_flow_ratio,
                            point.overhang_quartile.is_some(),
                            layer.global_layer_index == 0,
                            f64::from(distance),
                        ) * crate::scarf::sloped_flow_factor_multiplier(
                            role,
                            vertex.sloped,
                            &seam_cfg,
                        );
                        if !effective.is_finite() {
                            return Err(GCodeEmitError::Emit(format!(
                                "effective flow factor for role {role:?} is not finite: {effective}"
                            )));
                        }
                        effective as f32
                    };
                    let e_delta = if has_previous_point && !vertex.zero_e {
                        // Volumetric E: extruded volume (width × layer-height ×
                        // length) divided by the filament cross-section gives the
                        // filament length to feed. `effective_flow_factor` is the
                        // per-path modulation (1.0 normally; e.g. ~0.1 for ironing)
                        // combined with the flow-ratio and SAFC multipliers.
                        // Sloped ramps additionally scale E by the path's
                        // interpolated `e_ratio`. OrcaSlicer: GCode.cpp
                        // `_extrude` → Flow::mm3_per_mm.
                        distance
                            * point.width
                            * height_delta
                            * effective_flow_factor
                            * (vertex.e_ratio as f32)
                            / filament_area
                    } else {
                        0.0 // First point, no extrusion
                    };

                    state.e_position += e_delta;
                    *state.filament_per_tool.entry(active_tool).or_insert(0.0) += e_delta;

                    // Verbose diagnostic (`gcode_comments`): one
                    // `; filament: tool=<current_tool> role=<label>` line before
                    // this extrusion entity's first nonzero-E move. Travel-only
                    // and zero-extrusion entities never reach this branch.
                    if gcode_comments && !verbose_comment_emitted && e_delta != 0.0 && !is_travel {
                        let full_label = compat::type_label(self.compat_profile, role);
                        let role_label = full_label.strip_prefix(";TYPE:").unwrap_or(&full_label);
                        commands.push(GCodeCommand::Raw {
                            text: format!(
                                "; filament: tool={} role={}",
                                state.current_tool, role_label
                            ),
                        });
                        verbose_comment_emitted = true;
                    }

                    let (offset_x, offset_y) = self.extruder_offset_for_tool(active_tool);
                    // Per-point factor REPLACES the whole-entity scalar when
                    // present (fallback, never composition — see ADR-0052).
                    // Zero-speed roles resolve here, where the active tool
                    // and live move geometry are in scope (Phase C).
                    let feedrate = self.resolve_extrusion_feedrate(
                        role,
                        state.current_tool,
                        layer.global_layer_index,
                        profile
                            .and_then(|p| p.get(original_index).copied())
                            .unwrap_or(entity.path.speed_factor),
                        point.width,
                        height_delta,
                        effective_flow_factor,
                        small_perimeter_override,
                        if vertex.sloped { Some(&seam_cfg) } else { None },
                    )?;
                    let emit_x = point.x - offset_x;
                    let emit_y = point.y - offset_y;
                    let emit_z = if let Some(z_ratio) = vertex.z_ratio {
                        let z_low = f64::from(layer_z - height_delta);
                        let z_high = f64::from(layer_z);
                        (z_low + (z_high - z_low) * z_ratio) as f32 + z_offset
                    } else {
                        point.z + z_offset
                    };

                    let buffered = if arc_fitting_allowed
                        && !vertex.sloped
                        && has_previous_point
                        && e_delta > 0.0
                    {
                        if let Some((prev_x, prev_y, prev_z, prev_e)) = prev_emitted {
                            if prev_z == emit_z {
                                let continues = arc_run.as_ref().is_some_and(|run| {
                                    run.last_matches(
                                        point.width,
                                        effective_flow_factor,
                                        active_tool,
                                        feedrate,
                                    )
                                });
                                if !continues {
                                    flush_arc_run(
                                        &mut arc_run,
                                        role,
                                        self.relative,
                                        self.gcode_xy_decimals,
                                        arc_resolution_mm,
                                        commands,
                                    );
                                    arc_run = Some(ArcRun::new(RunStart {
                                        x: prev_x,
                                        y: prev_y,
                                        e_abs_before: prev_e,
                                    }));
                                }
                                arc_run
                                    .as_mut()
                                    .expect("arc run initialized")
                                    .push(RunSegment {
                                        x: emit_x,
                                        y: emit_y,
                                        z: emit_z,
                                        e_abs: state.e_position,
                                        f: feedrate,
                                        width: point.width,
                                        flow_factor: effective_flow_factor,
                                        tool: active_tool,
                                    });
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };

                    if !buffered {
                        flush_arc_run(
                            &mut arc_run,
                            role,
                            self.relative,
                            self.gcode_xy_decimals,
                            arc_resolution_mm,
                            commands,
                        );
                        commands.push(GCodeCommand::Move {
                            x: Some(emit_x),
                            y: Some(emit_y),
                            z: Some(emit_z),
                            // Emit E for any non-zero delta. Negative deltas (retracts) were
                            // previously dropped, which made wipe-tower's `generate_purge_paths`
                            // retract entity invisible in the live gcode stream.
                            e: if e_delta != 0.0 {
                                Some(state.e_position)
                            } else {
                                None
                            },
                            f: Some(feedrate),
                            role: role.clone(),
                        });
                    }
                    prev_emitted = Some((emit_x, emit_y, emit_z, state.e_position));

                    last_unshifted_xy = Some((point.x, point.y));
                    prev_point = Some(*point);
                    previous_kept_index = original_index as i64;
                }
                flush_arc_run(
                    &mut arc_run,
                    role,
                    self.relative,
                    self.gcode_xy_decimals,
                    arc_resolution_mm,
                    commands,
                );

                // Annotations whose point_index is past the last kept index
                // roll forward to just after the entity's last Move.
                for point_annotation in point_annotations {
                    if i64::from(point_annotation.point_index) > previous_kept_index {
                        match &point_annotation.kind {
                            LayerAnnotationKind::Comment(text) => {
                                commands.push(GCodeCommand::Comment { text: text.clone() });
                            }
                            LayerAnnotationKind::Raw(text) => {
                                commands.push(GCodeCommand::Raw { text: text.clone() });
                            }
                        }
                    }
                }

                // Post-loop wipes (canonical `GCode::extrude_loop`):
                // `wipe_on_loops_destination` then `wipe_inward`
                // (`offset_wipe_path_toward_support`) over the printed-prefix
                // inner walls, followed by support-prefix recording.
                if seam_transforms_active && !emit_vertices.is_empty() {
                    let loop_xy_f64: Vec<(f64, f64)> = loop_xy
                        .iter()
                        .map(|&(x, y)| (f64::from(x), f64::from(y)))
                        .collect();
                    let area = crate::scarf::signed_area_2d(&base_loop_points);
                    let is_ccw = area > 0.0;
                    let is_hole = area < 0.0;
                    let active_tool = state.current_tool;
                    let seam_end_f64 = *loop_xy_f64.last().expect("emit_vertices non-empty");
                    let mut wipe_start = seam_end_f64;
                    if seam_cfg.wipe_on_loops
                        && matches!(role, ExtrusionRole::OuterWall)
                        && self.resolved_config.wall_loops > 1
                        && loop_xy_f64.len() >= 2
                    {
                        if let Some(destination) = crate::scarf::wipe_on_loops_destination(
                            &loop_xy_f64,
                            nozzle_diameter_mm,
                            is_ccw,
                            is_hole,
                        ) {
                            let (offset_x, offset_y) = self.extruder_offset_for_tool(active_tool);
                            commands.push(GCodeCommand::Move {
                                x: Some(destination.0 as f32 - offset_x),
                                y: Some(destination.1 as f32 - offset_y),
                                z: None,
                                e: None,
                                f: Some(self.effective_wipe_speed_mm_s(role) * 60.0),
                                role: role.clone(),
                            });
                            last_unshifted_xy = Some((destination.0 as f32, destination.1 as f32));
                            wipe_start = destination;
                            suppress_retract_wipe = true;
                        }
                    }
                    if seam_cfg.wipe_inward
                        && seam_cfg.wipe_inward_distance.value > 0.0
                        && matches!(role, ExtrusionRole::OuterWall)
                        && self.wipe_for_tool(active_tool)
                        && loop_xy_f64.len() >= 2
                    {
                        let wipe_distance = self.wipe_distance_for_tool(active_tool).max(0.0);
                        if wipe_distance > 0.0 {
                            if let Some(support) =
                                wipe_support_by_region.get(&entity.region_key.region_id)
                            {
                                if !support.inner_lines.is_empty() {
                                    let actual_width = base_loop_points
                                        .first()
                                        .map_or(0.0, |point| f64::from(point.width));
                                    if actual_width > 0.0 {
                                        let requested = if seam_cfg.wipe_inward_distance.is_percent
                                        {
                                            seam_cfg.wipe_inward_distance.value / 100.0
                                                * actual_width
                                        } else {
                                            seam_cfg.wipe_inward_distance.value
                                        };
                                        let offset_dist = requested.min(actual_width);
                                        if offset_dist > 1e-6 {
                                            let seam_start = loop_xy_f64[0];
                                            let dir = crate::scarf::wipe_offset_direction(
                                                is_ccw, is_hole,
                                            );
                                            let max_support_distance =
                                                nozzle_diameter_mm.max(actual_width);
                                            if let Some(wipe_points) =
                                                crate::scarf::offset_wipe_path_toward_support(
                                                    &loop_xy_f64,
                                                    seam_start,
                                                    seam_end_f64,
                                                    wipe_start,
                                                    dir,
                                                    offset_dist,
                                                    f64::from(wipe_distance),
                                                    support,
                                                    max_support_distance,
                                                )
                                            {
                                                let (offset_x, offset_y) =
                                                    self.extruder_offset_for_tool(active_tool);
                                                let feedrate =
                                                    self.effective_wipe_speed_mm_s(role) * 60.0;
                                                let mut last_pt = wipe_start;
                                                for destination in wipe_points {
                                                    commands.push(GCodeCommand::Move {
                                                        x: Some(destination.0 as f32 - offset_x),
                                                        y: Some(destination.1 as f32 - offset_y),
                                                        z: None,
                                                        e: None,
                                                        f: Some(feedrate),
                                                        role: ExtrusionRole::Custom(
                                                            "Wipe".to_string(),
                                                        ),
                                                    });
                                                    last_pt = destination;
                                                }
                                                last_unshifted_xy =
                                                    Some((last_pt.0 as f32, last_pt.1 as f32));
                                                suppress_retract_wipe = true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if suppress_retract_wipe {
                        last_extrusion_path.clear();
                    }
                    if matches!(
                        role,
                        ExtrusionRole::OuterWall
                            | ExtrusionRole::InnerWall
                            | ExtrusionRole::ThinWall
                    ) {
                        wipe_support_by_region
                            .entry(entity.region_key.region_id)
                            .or_default()
                            .append(points, role);
                    }
                }

                // Remember this entity's emitted extrusion polyline as the
                // layer's wipe retrace source (`Wipe::path`).
                if seam_transforms_active {
                    if !suppress_retract_wipe
                        && loop_xy.len() >= 2
                        && !matches!(role, ExtrusionRole::Custom(name) if name == "Travel")
                    {
                        last_extrusion_path.clear();
                        last_extrusion_path.extend(loop_xy.iter().copied());
                    }
                } else if kept_indices_buf.len() >= 2
                    && !matches!(role, ExtrusionRole::Custom(name) if name == "Travel")
                {
                    last_extrusion_path.clear();
                    last_extrusion_path.extend(
                        kept_indices_buf
                            .iter()
                            .filter_map(|&i| points.get(i).map(|p| (p.x, p.y))),
                    );
                }

                // Canonical `GCode::_extrude` tracks the last non-gap extrusion
                // role (`m_last_notgapfill_extrusion_role`); `GapFill` and
                // travel-only custom paths leave it unchanged.
                if !matches!(role, ExtrusionRole::GapFill)
                    && !matches!(
                        role,
                        ExtrusionRole::Custom(name) if name == "GapInfill" || name == "Travel"
                    )
                {
                    state.last_non_gap_role = Some(role.clone());
                }

                // Emit canonical retract/z-hop/travel/unretract sequence after this entity,
                // BEFORE any ToolChange. OrcaSlicer ordering: retract → z-hop → travel →
                // T<n> → (unretract handled by next-entity start or wipe-tower prime).
                let entity_retracts = retracts_by_entity.get(&entity_idx);
                let entity_travels = travel_moves_by_entity.get(&entity.entity_id);
                let entity_z_hop = z_hops.get(&entity_idx);
                // Canonical `GCode::retract` lift gate: evaluated once per
                // entity with the outgoing tool (`lift_tool`) so the lift-up
                // and matching lift-down can never disagree across a toolchange.
                let lift_tool = state.current_tool;
                let lift_this_entity = if entity_z_hop.is_some() {
                    self.should_lift(
                        layer_z,
                        is_bottom_layer,
                        state.last_non_gap_role.as_ref(),
                        lift_tool,
                    )?
                } else {
                    false
                };

                // Canonical `GCode::travel_to`: emit the travel acceleration
                // line at the start of the travel sequence (before the
                // retract / lift / XY move it governs).
                if entity_travels.is_some_and(|travels| !travels.is_empty()) {
                    self.emit_travel_acceleration(layer.global_layer_index, commands, state);
                }

                // Canonical `GCode::needs_retraction` minimum-travel gate:
                // suppress this entity's retract/wipe/unretract pair when the
                // attached travel XY length is below the threshold. No attached
                // travel_moves means explicit retracts stay untouched.
                let min_travel = self.retraction_minimum_travel_for_tool(lift_tool);
                let entity_retract_suppressed = if min_travel > 0.0 {
                    match (last_unshifted_xy, entity_travels) {
                        (Some(start), Some(travels)) if !travels.is_empty() => {
                            attached_travel_xy_length(start, travels.as_slice()) < min_travel
                        }
                        _ => false,
                    }
                } else {
                    false
                };

                // 1. Retracts (before tool change and travel), with canonical
                // `Wipe::calculateWipeRetractionLengths` split and wipe retrace
                // moves when `wipe` is enabled for the active tool.
                if !entity_retract_suppressed {
                    if let Some(retracts) = entity_retracts {
                        let active_tool = state.current_tool;
                        let wipe_enabled = self.wipe_for_tool(active_tool);
                        let wipe_distance = self.wipe_distance_for_tool(active_tool).max(0.0);
                        let (offset_x, offset_y) = self.extruder_offset_for_tool(active_tool);
                        let wipe_speed = self.effective_wipe_speed_mm_s(role);
                        let firmware = self.firmware_retraction_enabled();
                        for r in retracts.iter().filter(|r| !r.is_unretract) {
                            let mode = self.effective_retract_mode(r.mode);
                            let path_len = polyline_xy_length(&last_extrusion_path);
                            let wipe_path_len = path_len.min(wipe_distance);
                            let retrace = if !suppress_retract_wipe
                                && wipe_enabled
                                && wipe_distance > 0.0
                                && last_extrusion_path.len() >= 2
                                && wipe_path_len > WIPE_EPSILON
                            {
                                build_wipe_retrace(&last_extrusion_path, wipe_distance)
                            } else {
                                Vec::new()
                            };
                            if retrace.is_empty() {
                                commands.push(GCodeCommand::Retract {
                                    length: r.length,
                                    speed: retract_feedrate(r.speed),
                                    mode,
                                });
                                continue;
                            }
                            let split = calculate_wipe_retraction_lengths(
                                r.length,
                                self.retract_before_wipe_for_tool(active_tool),
                                self.retract_after_wipe_for_tool(active_tool),
                                r.speed,
                                wipe_path_len,
                                wipe_speed,
                            );
                            let emit_before = split.before_wipe > WIPE_EPSILON;
                            if emit_before {
                                commands.push(GCodeCommand::Retract {
                                    length: split.before_wipe,
                                    speed: retract_feedrate(r.speed),
                                    mode,
                                });
                            }
                            // The serializer's E accumulator is debited only by
                            // Gcode-mode retract commands.
                            let pre_acc =
                                if emit_before && matches!(mode, slicer_ir::RetractMode::Gcode) {
                                    split.before_wipe
                                } else {
                                    0.0
                                };
                            let mut cumulative_during = 0.0_f32;
                            let mut prev = last_extrusion_path[last_extrusion_path.len() - 1];
                            for dest in &retrace {
                                let seg_dx = dest.0 - prev.0;
                                let seg_dy = dest.1 - prev.1;
                                let seg_len = (seg_dx * seg_dx + seg_dy * seg_dy).sqrt();
                                prev = *dest;
                                let seg_during = if split.during_wipe > WIPE_EPSILON
                                    && wipe_path_len > WIPE_EPSILON
                                {
                                    split.during_wipe * seg_len / wipe_path_len
                                } else {
                                    0.0
                                };
                                cumulative_during += seg_during;
                                let e = if split.during_wipe > WIPE_EPSILON {
                                    Some(state.e_position - pre_acc - cumulative_during)
                                } else {
                                    None
                                };
                                commands.push(GCodeCommand::Move {
                                    x: Some(dest.0 - offset_x),
                                    y: Some(dest.1 - offset_y),
                                    z: None,
                                    e,
                                    f: Some(wipe_speed * 60.0),
                                    role: ExtrusionRole::Custom("Wipe".to_string()),
                                });
                            }
                            if firmware && split.during_wipe > WIPE_EPSILON {
                                // Firmware retract/unretract leave the serializer
                                // E accumulator untouched, so absorb the
                                // during-wipe E delta into the emitter cursor.
                                state.e_position -= split.during_wipe;
                            }
                            if split.after_wipe > WIPE_EPSILON {
                                commands.push(GCodeCommand::Retract {
                                    length: split.after_wipe,
                                    speed: retract_feedrate(r.speed),
                                    mode,
                                });
                            }
                            // Canonical `Wipe::wipe` resets the stored path after
                            // wiping so a second retract in the same entity does
                            // not repeat it.
                            last_extrusion_path.clear();
                        }
                    }
                }
                // 2. Z-hop up (before travel): canonical `GCodeWriter::travel_to_xyz`
                // vertical / slope-lift shapes selected by `z_hop_types`.
                if lift_this_entity {
                    if let Some(zh) = entity_z_hop {
                        let hop_z = layer_z + zh.hop_height + z_offset;
                        let travel_role = ExtrusionRole::Custom("Travel".to_string());
                        let travel_f =
                            self.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index);
                        let hop_type = self.z_hop_type_for_tool(lift_tool)?;
                        let dz = zh.hop_height;
                        let slope_rad = self.travel_slope_for_tool(lift_tool).to_radians();
                        let travel_delta = entity_travels
                            .and_then(|travels| travels.first())
                            .and_then(|tm| {
                                let (sx, sy) = last_unshifted_xy?;
                                let tx = tm.x.unwrap_or(sx);
                                let ty = tm.y.unwrap_or(sy);
                                Some((tx - sx, ty - sy))
                            });
                        let (dx, dy) = travel_delta.unwrap_or((0.0, 0.0));
                        let d_xy = (dx * dx + dy * dy).sqrt();
                        let slope_allowed = matches!(hop_type, ZHopType::Slope | ZHopType::Auto)
                            && d_xy > 0.0
                            && slope_rad > 0.0
                            && dz.atan2(d_xy) < slope_rad;
                        if slope_allowed {
                            let extent = dz / slope_rad.tan();
                            let dir_x = dx / d_xy;
                            let dir_y = dy / d_xy;
                            let (sx, sy) = last_unshifted_xy.unwrap_or((0.0, 0.0));
                            let (offset_x, offset_y) = self.extruder_offset_for_tool(lift_tool);
                            commands.push(GCodeCommand::Move {
                                x: Some(sx + dir_x * extent - offset_x),
                                y: Some(sy + dir_y * extent - offset_y),
                                z: Some(hop_z),
                                e: None,
                                f: travel_f,
                                role: travel_role,
                            });
                        } else {
                            commands.push(GCodeCommand::Move {
                                x: None,
                                y: None,
                                z: Some(hop_z),
                                e: None,
                                f: travel_f,
                                role: travel_role,
                            });
                        }
                    }
                }
                // 3. Travel moves (before tool change)
                if let Some(travels) = entity_travels {
                    let (offset_x, offset_y) = self.extruder_offset_for_tool(state.current_tool);
                    let (jerk_cfg, max_jerk_x, max_jerk_y) =
                        self.jerk_motion_for_tool(state.current_tool)?;
                    for tm in travels.iter() {
                        debug_assert!(
                            tm.entity_id == entity.entity_id,
                            "dangling travel anchor: entity_id={}",
                            tm.entity_id
                        );
                        let jerk = select_travel_jerk(&jerk_cfg, layer.global_layer_index == 0);
                        self.emit_jerk_change(jerk, max_jerk_x, max_jerk_y, state, commands);
                        commands.push(GCodeCommand::Move {
                            x: tm.x.map(|x| x - offset_x),
                            y: tm.y.map(|y| y - offset_y),
                            z: None,
                            e: None,
                            f: tm.f.or_else(|| {
                                self.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index)
                            }),
                            role: ExtrusionRole::Custom("Travel".to_string()),
                        });
                        if tm.x.is_some() || tm.y.is_some() {
                            let mut xy = last_unshifted_xy.unwrap_or((0.0, 0.0));
                            if let Some(x) = tm.x {
                                xy.0 = x;
                            }
                            if let Some(y) = tm.y {
                                xy.1 = y;
                            }
                            last_unshifted_xy = Some(xy);
                        }
                    }
                }

                // 4. Check for tool change after this entity (AFTER retract/travel)
                if let Some((tc_index, tc)) = tool_changes.get(&entity_idx) {
                    // Defensive guard: verify that at least one ExtrusionRole::WipeTower
                    // entity follows each ToolChange in the layer. If not, the wipe-tower
                    // module has not emitted purge geometry, and the bare ToolChange would
                    // produce bad output (NC1).
                    //
                    // Guard is ONLY active when enable_prime_tower=true. Single-material
                    // prints (enable_prime_tower=false, the default) skip the check entirely.
                    if self.resolved_config.enable_prime_tower {
                        // Heuristic: verify the wipe-tower module inserted at least one
                        // ExtrusionRole::WipeTower entity in this layer. After cross-layer
                        // tool rotation (apply_cross_layer_tool_rotation), tool_change
                        // positions may shift relative to WipeTower insertions, so this
                        // guard uses a layer-scoped check rather than the stricter
                        // per-tool_change position check.
                        let has_wipe_in_layer = layer
                            .ordered_entities
                            .iter()
                            .any(|e| matches!(e.role, ExtrusionRole::WipeTower));

                        // The belt purge prism replaces the tower. Flush-into
                        // does not: the module still visits the tower with at
                        // least the minimal purge.
                        let has_belt_purge_target = matches!(
                            self.resolved_config
                                .extensions
                                .get("belt_purge_tower_enabled"),
                            Some(slicer_ir::ConfigValue::Bool(true))
                        ) && layer
                            .ordered_entities
                            .iter()
                            .any(|e| e.tool_index == tc.to_tool);

                        // `WipeTower::is_valid_last_layer` intentionally skips
                        // the extruder's last-layer purge/finish-layer when
                        // `extruder_printable_height` is configured; such a
                        // layer legitimately carries no WipeTower entity.
                        let height_limited_last_layer = match self
                            .resolved_config
                            .extensions
                            .get("extruder_printable_height")
                        {
                            Some(slicer_ir::ConfigValue::List(items)) => {
                                items.iter().any(|item| match item {
                                    slicer_ir::ConfigValue::Float(height) => *height > 0.0,
                                    slicer_ir::ConfigValue::Int(height) => *height > 0,
                                    _ => false,
                                })
                            }
                            Some(slicer_ir::ConfigValue::Float(height)) => *height > 0.0,
                            Some(slicer_ir::ConfigValue::Int(height)) => *height > 0,
                            _ => false,
                        };

                        if !has_wipe_in_layer
                            && !has_belt_purge_target
                            && !height_limited_last_layer
                        {
                            return Err(GCodeEmitError::MissingToolchangePurge {
                                layer_index: layer.global_layer_index,
                                tool_change_index: *tc_index,
                            });
                        }

                        // Synthesize the pre-T<n> retract. The wipe-tower module's
                        // retract entity is inserted at `after_entity_index + 1` and
                        // therefore serializes AFTER T<n> — but physical correctness
                        // requires the retract BEFORE T<n> so the unloading filament
                        // doesn't smear on travel. Until the SDK exposes a way to
                        // push a TravelRetract from a finalization-stage module, the
                        // host emitter owns this retract synthesis. Gated on
                        // enable_prime_tower so single-material prints are untouched.
                        // (See packet 58 tool-rotation scheduling contract follow-up (i).)
                        commands.push(GCodeCommand::Retract {
                            // Retract the outgoing tool's filament by its
                            // canonical toolchange length (`retract_for_toolchange`).
                            length: self.retract_length_toolchange_for_tool(tc.from_tool),
                            speed: 2400.0,
                            mode: self.effective_retract_mode(slicer_ir::RetractMode::Gcode),
                        });
                    }

                    self.push_pre_toolchange_tower_travel(
                        layer.global_layer_index,
                        commands,
                        state,
                    );
                    let on_first_layer = summary.emitted_rows == 1;
                    if ooze.enabled {
                        if let Some(pre_cmd) = crate::ooze::pre_toolchange_command(
                            self.flavor,
                            tc.from_tool,
                            self.tool_extension_i64(tc.from_tool, "idle_temperature")
                                .unwrap_or(0),
                            ooze.standby_temperature_delta,
                            self.active_nozzle_temp_for(tc.from_tool, on_first_layer),
                        ) {
                            commands.push(pre_cmd);
                        }
                    }
                    commands.push(GCodeCommand::ToolChange {
                        after_entity_index: tc.after_entity_index,
                        from: tc.from_tool,
                        to: tc.to_tool,
                    });
                    state.pending_toolchange_restart = true;
                    self.push_toolchange_continuity_move(
                        tc.from_tool,
                        tc.to_tool,
                        last_unshifted_xy,
                        layer.global_layer_index,
                        commands,
                        state,
                    );
                    state.current_tool = tc.to_tool;
                    if let Some(pa_cmd) = self.pressure_advance_command_for_tool(tc.to_tool) {
                        commands.push(pa_cmd);
                    }
                    if ooze.enabled {
                        if let Some(post_cmd) = crate::ooze::post_toolchange_command(
                            tc.to_tool,
                            self.tool_extension_i64(tc.to_tool, "idle_temperature")
                                .unwrap_or(0),
                            ooze.standby_temperature_delta,
                            self.active_nozzle_temp_for(tc.to_tool, on_first_layer),
                        ) {
                            commands.push(post_cmd);
                        }
                    }
                    // A tool change starts a new per-color extrusion fragment:
                    // force the next entity to re-emit its `;TYPE:` label even
                    // when its role equals the pre-change entity's role.
                    // Without this, a color whose purge is scheduled elsewhere
                    // (no wipe-tower entity between the two outer walls) has
                    // its outer wall silently coalesced under the PREVIOUS
                    // color's `;TYPE:Outer wall` header — breaking ADR-0013's
                    // one-contiguous-fragment-per-color accounting and any
                    // viewer that segments features by TYPE header.
                    state.prev_role = None;
                    state.prev_width = None;
                }

                // 5. Emit Comment/Raw annotations attached to this entity index,
                // in the deterministic order they appear in `annotations`.
                if let Some(anns) = annotations_by_entity.get(&entity_idx) {
                    for ann in anns {
                        match &ann.kind {
                            LayerAnnotationKind::Comment(text) => {
                                commands.push(GCodeCommand::Comment { text: text.clone() });
                            }
                            LayerAnnotationKind::Raw(text) => {
                                commands.push(GCodeCommand::Raw { text: text.clone() });
                            }
                        }
                    }
                }

                // 6. Z-hop down (after tool change)
                if lift_this_entity {
                    commands.push(GCodeCommand::Move {
                        x: None,
                        y: None,
                        z: Some(layer_z + z_offset),
                        e: None,
                        f: self.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index),
                        role: ExtrusionRole::Custom("Travel".to_string()),
                    });
                }
                // 7. Unretracts (after tool change, before next entity)
                if !entity_retract_suppressed {
                    if let Some(retracts) = entity_retracts {
                        for r in retracts.iter().filter(|r| r.is_unretract) {
                            let restart_extra = if state.pending_toolchange_restart {
                                state.pending_toolchange_restart = false;
                                self.retract_restart_extra_toolchange_for_tool(state.current_tool)
                            } else {
                                self.retract_restart_extra_for_tool(state.current_tool)
                            };
                            let mode = self.effective_retract_mode(r.mode);
                            let speed = match mode {
                                slicer_ir::RetractMode::Gcode => {
                                    self.deretraction_feedrate(state.current_tool, r.speed)
                                }
                                slicer_ir::RetractMode::Firmware => retract_feedrate(r.speed),
                            };
                            commands.push(GCodeCommand::Unretract {
                                length: r.length + restart_extra,
                                speed,
                                mode,
                            });
                        }
                    }
                }
            }

            // Close the final by-layer object run at layer end; runs never cross
            // a layer boundary.
            if let (Some(plan), Some(previous)) = (object_markers, active_object_id.take()) {
                commands.extend(plan.end_commands(&previous));
            }

            // Trailing annotations whose anchor lies past the last entity
            // (e.g. layer with no ordered_entities) are still emitted in
            // declaration order so guest-emitted comments/raw lines are not
            // silently dropped.
            for ann in trailing_annotations {
                match &ann.kind {
                    LayerAnnotationKind::Comment(text) => {
                        commands.push(GCodeCommand::Comment { text: text.clone() });
                    }
                    LayerAnnotationKind::Raw(text) => {
                        commands.push(GCodeCommand::Raw { text: text.clone() });
                    }
                }
            }

            // Canonical `GCode::process_layers` runs the SpiralVase filter on
            // every layer (disabled layers feed the reader to track positions).
            if let (Some(spiral), Some(start)) = (spiral.as_mut(), spiral_layer_start) {
                let enabled = self.spiral_layer_enabled(layer);
                spiral.enable(enabled);
                let layer_commands = commands.split_off(start);
                let last_layer = Some(row_index) == last_emitting_index;
                let transformed = spiral.process_layer(layer_commands, last_layer);
                commands.extend(transformed);
            }
        }

        // Canonical `GCode::_do_export`: when recovery was enabled at layer 2,
        // disable it after this instance's last layer. Only `Enable` emits the
        // end-of-print M413 S0 (a layer-2 `Disable` is already off).
        if second_layer_things_done && plr_mode == PowerLossRecoveryMode::Enable {
            if let Some(text) = self
                .flavor
                .enable_power_loss_recovery(PowerLossRecoveryMode::Disable)
            {
                commands.push(GCodeCommand::Raw {
                    text: text.trim_end_matches(['\n', '\r']).to_string(),
                });
            }
        }

        if summary.emitted_rows > 0 {
            state.finished_instances += 1;
        }
        Ok(summary)
    }
}

/// Reconcile travel moves to route through finalization geometry (Skirt, Brim,
/// WipeTower) without modifying `ordered_entities`.
///
/// This pass runs on each `LayerCollectionIR` *before* `emit_gcode` so that
/// travel transitions correctly incorporate finalization geometry.
///
/// Invariants:
/// - `ordered_entities` is never modified.
/// - Only `travel_moves` is mutated (new entries appended).
/// - If no Skirt, Brim or WipeTower entities exist, the layer is unchanged
///   (no-op).
pub fn reconcile_finalization_travel(
    layer: &mut LayerCollectionIR,
    travel_f_mm_per_min: Option<f32>,
) {
    let entities = &layer.ordered_entities;
    let is_adhesion =
        |role: &ExtrusionRole| matches!(role, ExtrusionRole::Skirt | ExtrusionRole::Brim);

    // Collect indices of wipe tower entities
    let wipe_indices: Vec<usize> = entities
        .iter()
        .enumerate()
        .filter(|(_, e)| e.role == ExtrusionRole::WipeTower)
        .map(|(i, _)| i)
        .collect();

    if wipe_indices.is_empty() && !entities.iter().any(|e| is_adhesion(&e.role)) {
        return; // no-op
    }

    // AC1: Where a run of skirt or brim loops ends, add a travel move to the
    // start of whatever prints next. A following wipe tower is left to AC2.
    for pair in entities.windows(2) {
        let (from, to) = (&pair[0], &pair[1]);
        if !is_adhesion(&from.role) || to.role == from.role || to.role == ExtrusionRole::WipeTower {
            continue;
        }
        if let Some(start) = to.path.points.first() {
            layer.travel_moves.push(TravelMove {
                entity_id: from.entity_id,
                x: Some(start.x),
                y: Some(start.y),
                z: None,
                f: travel_f_mm_per_min,
            });
        }
    }

    // AC2: If wipe tower entities exist, add travel moves that route to the
    // wipe tower start from the preceding entity.
    for &wipe_idx in &wipe_indices {
        if wipe_idx > 0 {
            let wipe_entity = &entities[wipe_idx];
            if let Some(wipe_start) = wipe_entity.path.points.first() {
                layer.travel_moves.push(TravelMove {
                    entity_id: entities[wipe_idx - 1].entity_id,
                    x: Some(wipe_start.x),
                    y: Some(wipe_start.y),
                    z: None,
                    f: travel_f_mm_per_min,
                });
            }
        }
    }

    // Keep travel_moves sorted by anchored entity position for deterministic emission.
    let id_to_idx: std::collections::HashMap<u64, usize> = entities
        .iter()
        .enumerate()
        .map(|(i, e)| (e.entity_id, i))
        .collect();
    layer
        .travel_moves
        .sort_by_key(|tm| id_to_idx.get(&tm.entity_id).copied().unwrap_or(usize::MAX));
}

/// World-space XY centre of an [`ObjectMesh`]'s placed bounding box, in mm.
///
/// The quantity is canonical's inter-object travel target: `GCode::_do_export`
/// (`src/libslic3r/GCode.cpp`) emits `travel_to(Point(0, 0))` *after*
/// `set_origin(instance.shift)`, and OrcaSlicer's 3MF loader recentres each
/// object onto its bounding box while carrying the placement in `shift`, so
/// the move lands on the placed instance's XY bbox centre (measured 2026-12-01
/// on the installed OrcaSlicer 2.5.1: `G1 X110 Y10` for a cube spanning
/// x 100–120 / y 0–20; `G1 X120 Y5` for a triangle spanning x 100–140 /
/// y 0–10). This port bakes placement into world-space geometry, so the same
/// target is the placed bbox centre.
///
/// The placement rule mirrors `object_world_z_extent`
/// (`crates/slicer-model-io/src/loader.rs`) for X/Y: every vertex is run
/// through `ObjectMesh::transform`'s 4x4 matrix, and an all-zero matrix is
/// treated as identity through `Transform3d::is_all_zero_matrix` — the legacy
/// `[0.0; 16]` fixture convention, distinct from the real diagonal
/// `Transform3d::IDENTITY` (see `Transform3d` in
/// `crates/slicer-ir/src/slice_ir.rs`).
///
/// `None` when the mesh has no vertices or the resulting bounds are not
/// finite; the caller then falls back to the instance's row geometry.
fn object_world_xy_centre(object: &ObjectMesh) -> Option<(f32, f32)> {
    let matrix = &object.transform.matrix;
    let identity = slicer_ir::Transform3d::is_all_zero_matrix(matrix);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for vertex in &object.mesh.vertices {
        let (x, y) = if identity {
            (vertex.x, vertex.y)
        } else {
            let x = vertex.x as f64;
            let y = vertex.y as f64;
            let z = vertex.z as f64;
            (
                (matrix[0] * x + matrix[4] * y + matrix[8] * z + matrix[12]) as f32,
                (matrix[1] * x + matrix[5] * y + matrix[9] * z + matrix[13]) as f32,
            )
        };
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(((min_x + max_x) * 0.5, (min_y + max_y) * 0.5))
    } else {
        None
    }
}

/// XY centre of an instance's partitioned row geometry, in mm.
///
/// Fallback for the inter-object travel target when the incoming instance's
/// [`ObjectMesh`] carries no placeable vertices (hand-built emitter fixtures,
/// or a mesh that produced entities without vertices). The partition only
/// keeps rows with at least one entity, so this is populated whenever the
/// driver is about to emit an instance.
fn rows_xy_centre(rows: &[LayerCollectionIR]) -> Option<(f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for row in rows {
        for entity in &row.ordered_entities {
            for point in &entity.path.points {
                min_x = min_x.min(point.x);
                min_y = min_y.min(point.y);
                max_x = max_x.max(point.x);
                max_y = max_y.max(point.y);
            }
        }
    }
    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(((min_x + max_x) * 0.5, (min_y + max_y) * 0.5))
    } else {
        None
    }
}

/// `true` when `object_id` names one of the print's instances.
///
/// An entity's `region_key.object_id` that is **not** an instance id is a
/// plate-level shared entity: the skirt-brim module stamps its merged brim as
/// `"brim"` and its skirt as `"__skirt__"`
/// (`modules/core-modules/skirt-brim/src/lib.rs`), and the belt purge tower as
/// `BELT_PURGE_TOWER_OBJECT_ID` (`crates/slicer-ir/src/belt.rs`) — none of
/// which is a `MeshIR.objects` identity.
fn is_instance_id(instance_ids: &std::collections::HashSet<&str>, object_id: &str) -> bool {
    instance_ids.contains(object_id)
}

/// The first object that emits anything, with the tool its first emitted entity
/// runs on.
///
/// "First emitting" means the first object in `objects` order that **owns** at
/// least one entity (packet 58 review ruling 1): that object's instance is the
/// one the plate-level shared entities attach to, so its first emitted entity
/// may be a shared skirt/brim in a row that precedes the object's own geometry.
/// The returned tool is therefore that instance's first *kept* entity's tool —
/// the tool the by-object header's pressure-advance line must name — and is
/// `None` when no object owns an entity (nothing prints).
///
/// `instance_ids` is `MeshIR.objects` identity order (index = object index).
fn first_emitting_instance(
    layers: &[LayerCollectionIR],
    instance_ids: &[&str],
) -> Option<(usize, u32)> {
    // One map for both scans: `objects` order is the instance list's order, and
    // a linear `position` per entity would make this pass quadratic on a plate
    // with many objects.
    let mut index_by_id: HashMap<&str, usize> = HashMap::with_capacity(instance_ids.len());
    for (index, object_id) in instance_ids.iter().enumerate() {
        index_by_id.entry(*object_id).or_insert(index);
    }
    let mut owns = vec![false; instance_ids.len()];
    for layer in layers {
        for entity in &layer.ordered_entities {
            if let Some(&index) = index_by_id.get(entity.region_key.object_id.as_str()) {
                owns[index] = true;
            }
        }
    }
    let owner_index = owns.iter().position(|owned| *owned)?;
    let owner_id = instance_ids[owner_index];
    layers.iter().find_map(|layer| {
        layer
            .ordered_entities
            .iter()
            .find(|entity| {
                let object_id = entity.region_key.object_id.as_str();
                object_id == owner_id || !index_by_id.contains_key(object_id)
            })
            .map(|entity| (owner_index, entity.tool_index))
    })
}

/// Where one row's original entity anchor lands in an object's partitioned row.
///
/// Produced by [`partition_instance_rows`]'s remap and consumed by the
/// index-anchored side tables (`tool_changes`, `z_hops`, `retracts`,
/// `annotations`) it filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnchorRemap {
    /// The anchored entity belongs to this object; emit the anchor here.
    Kept(u32),
    /// The anchor sat **past** the row's last entity — production's
    /// "trailing" position (`after_entity_index = u32::MAX`, e.g. the
    /// part-cooling module's fan-off annotation). Re-seated just past the kept
    /// set, which keeps it trailing; it is never clamped onto a kept entity.
    Trailing(u32),
    /// The anchored entity belongs to another object: the anchor is dropped.
    Removed,
}

/// Whether a partition also carries the plate-level **shared** entities.
///
/// An entity is shared when its `region_key.object_id` matches no
/// [`ObjectMesh`] id in the print (`is_instance_id`): the skirt-brim module
/// stamps its merged brim as `"brim"` and its skirt as `"__skirt__"`, and the
/// belt purge tower as `BELT_PURGE_TOWER_OBJECT_ID`
/// (`crates/slicer-ir/src/belt.rs`). None of those is an instance identity, so
/// a strict per-object filter would silently drop every one of them (review
/// finding: a by-object slice lost the default-on skirt and brim entirely).
///
/// Canonical `Print::process` prints a skirt and a brim **per object** (its
/// per-object skirt hard error assumes the geometry is there, and
/// `Brim.cpp::make_brim_ears_auto`'s family generates it per instance). This
/// port's merged entities carry no object identity, so they print once, with
/// the first emitting instance; per-object placement is packet
/// `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` plus ticket 197.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedEntities {
    /// Keep only this instance's own entities — every instance but the first
    /// emitting one.
    Excluded,
    /// Also keep the shared entities, in their row-relative position. Exactly
    /// one instance (the first emitting one) may pass this.
    Included,
}

/// Split a whole-print row collection into one object instance's rows, with the
/// index-anchored side tables remapped onto the filtered entity vector.
///
/// Canonical `GCode::_do_export` (`src/libslic3r/GCode.cpp`) exports a
/// `print_sequence = "by object"` job as one single-object
/// `GCode::process_layers` pass per instance: each object carries only its own
/// layers and its own side data, and no cross-object layer merge happens
/// anywhere. This port finalizes one mixed row per global layer, so an
/// instance's rows are the per-object *partition* of those rows.
///
/// `instance_ids` is the print's `MeshIR.objects` identity list. An entity
/// whose `region_key.object_id` is **absent** from it is a plate-level shared
/// entity (brim / skirt / belt purge tower / any unknown id), not another
/// instance's: with [`SharedEntities::Included`] it is kept alongside this
/// instance's own entities, in its row-relative position, and a row is copied
/// when it holds at least one owned **or** one shared entity. With
/// [`SharedEntities::Excluded`] the row needs one of this instance's own
/// entities, and a shared entity anchors nothing (its side-table rows are
/// dropped like any other non-kept anchor). Only the first emitting instance
/// passes `Included`; see `DefaultGCodeEmitter::emit_from_reconciled_layers`.
///
/// The remap is not optional. An entity's position in `ordered_entities` is the
/// anchor space of `tool_changes`, `z_hops`, `retracts` and `annotations`, so
/// filtering the entity vector without remapping silently re-anchors every
/// side-table entry: a retract authored after object B's entity fires after
/// whatever entity now occupies that index in object A's row. Anchors that land
/// on an entity this object does not own are dropped, never clamped — a clamp
/// would move the anchor onto an unrelated entity, which is the same aliasing
/// defect spelled differently. The two row-level exceptions below (the first
/// anchor-0 annotation, and a row-end retract or z-hop) are row events, not
/// another object's path, so they are copied instead of dropped.
///
/// The one exception is a **row-level** annotation: the **first** annotation of
/// the row whose `after_entity_index` is `0` means "after this row's first
/// entity" (the production writer is `FinalizationOutputBuilder::push_fan_speed`
/// in `crates/slicer-sdk/src/traits.rs`, which anchors every layer's duty
/// `M106`/`M107` there). Its anchor names the row, not an object's path, so it
/// is copied into every instance's copy of the row at anchor `0`; without that,
/// the fan command rides object A's first entity and every later instance
/// prints its layers fan-off after A's trailing `M107`. The command **text**
/// keeps its plate-time value — per-instance cooling is packet 58 divergence 4
/// / ticket 200.
///
/// Only the **first** anchor-0 annotation of a row is row-level; every later
/// anchor-0 annotation remaps through [`AnchorRemap`] like any other anchor.
/// Anchor 0 is not a unique row-level marker: `PartCooling::run_finalization`
/// (`modules/core-modules/part-cooling/src/lib.rs`) anchors its overhang bridge
/// bump at `entity_idx - 1`, or `0` when the bridge run *starts* at row index 0
/// **or 1**, and its restore at the last bridge entity's index. A row whose
/// bridge run starts at index 1 therefore carries two anchor-0 annotations —
/// the layer duty and the bump. Copying every anchor-0 annotation hands object
/// B's layers the bridge-fan speed that belongs to object A's bridge, while the
/// restore (anchored on A's last bridge entity) is dropped for B as another
/// object's anchor, so B never returns to the layer duty (review finding N1).
/// Treating only the first as row-level keeps the duty on every instance and
/// routes the bump through the normal remap: kept (or remapped) in the copy
/// that keeps entity 0 — including the shared owner's copy when entity 0 is a
/// shared entity — and dropped as [`AnchorRemap::Removed`] in every other
/// instance's copy.
///
/// **Producer push-order dependency.** "First" means first in
/// `LayerCollectionIR::annotations`, which preserves the producer's push order:
/// `FinalizationOutputBuilder::apply_to` (`crates/slicer-sdk/src/traits.rs`)
/// appends the builder's annotations in push order (and the annotation push in
/// `crates/slicer-wasm-host/src/host.rs` relays each guest call in call order).
/// `PartCooling::run_finalization` pushes exactly one layer duty via
/// `push_fan_speed` per row **before** any overhang bump or restore
/// `push_annotation` for that row — the `fan_max_speed == 0` early return pushes
/// a single `M107` and no bumps at all — so a row's first anchor-0 annotation is
/// always the duty. A future module that pushes a non-duty anchor-0 annotation
/// first, or a producer that reorders a row's annotations, invalidates this
/// rule: revisit it then, don't widen it.
///
/// **Row-end motion events.** A `retracts` or `z_hops` entry whose
/// `after_entity_index` is the row's **last** entity
/// (`ordered_entities.len() - 1`) is a row-level *layer-change* retract or
/// lift, not an entity-specific one: the
/// `LayerStageCommit::PathOptimization` arm of `apply`
/// (`crates/slicer-runtime/src/layer_executor.rs`) stamps the deferred
/// retract/z-hop queue with exactly that end-of-layer anchor, because the
/// producer carries no anchor of its own (ADR-0020). Attributed through the
/// ordinary remap it would fire only in the instance that owns the row's last
/// entity, and every other instance's export would change layers without
/// retracting or lifting — canonical retracts and lifts every object at every
/// layer change (`GCode::change_layer`, `src/libslic3r/GCode.cpp`). The entry is
/// therefore copied into **every** copy of the row that keeps at least one
/// entity, re-seated at that copy's last kept entity (`kept_count - 1`); for the
/// owning instance that is the same index the ordinary remap yields.
///
/// Three neighbours deliberately keep their own rules:
/// - `tool_changes` are never copied: a tool change anchored at the last entity
///   is entity-specific and stays dropped for non-owners (AC-2's
///   `side_table_remap` asserts exactly that).
/// - `annotations` are never copied by this rule; the first anchor-0 annotation
///   has its own row-level rule above.
/// - `travel_moves` are never copied: the deferred travel's target lies inside
///   one object's geometry (it is keyed by `entity_id` and filtered with the
///   kept entities), and a copy would send every instance there. The resulting
///   quirk — each instance now retracts and hops at its row end but does not
///   travel to the next row's start — is recorded in the packet's Deviations.
///
/// `travel_moves`, `speed_profiles` and `support_entity_identities` are keyed by
/// `PrintEntity::entity_id`, so they are filtered by membership in the kept
/// entity set. Rows with no kept entity are omitted entirely: an object's Z
/// sequence is its own participation, not the global layer count.
///
/// The cross-layer tool-rotation carry is the caller's job: it must run on the
/// *partitioned* rows (canonical re-plans `ToolOrdering` per object, so the
/// carry starts fresh at each instance), never on the whole-print vector.
pub fn partition_instance_rows(
    layers: &[LayerCollectionIR],
    object_id: &str,
    instance_ids: &[&str],
    shared: SharedEntities,
) -> Vec<LayerCollectionIR> {
    let include_shared = shared == SharedEntities::Included;
    // One lookup set per call: the shared predicate is evaluated per entity, and
    // a linear scan of the instance list there would make the owner's partition
    // O(rows x entities x objects).
    let instances: std::collections::HashSet<&str> = instance_ids.iter().copied().collect();
    let mut rows = Vec::new();
    for layer in layers {
        let kept: Vec<usize> = layer
            .ordered_entities
            .iter()
            .enumerate()
            .filter(|(_, entity)| {
                let id = entity.region_key.object_id.as_str();
                id == object_id || (include_shared && !is_instance_id(&instances, id))
            })
            .map(|(index, _)| index)
            .collect();
        if kept.is_empty() {
            continue;
        }

        // Old row index -> new position, for the index-anchored side tables.
        // `None` marks an entity that belongs to another object.
        let mut old_to_new: Vec<Option<u32>> = vec![None; layer.ordered_entities.len()];
        let mut entities = Vec::with_capacity(kept.len());
        for (new_index, &old_index) in kept.iter().enumerate() {
            old_to_new[old_index] = Some(new_index as u32);
            entities.push(layer.ordered_entities[old_index].clone());
        }
        let kept_count = kept.len() as u32;
        let remap = |anchor: u32| match old_to_new.get(anchor as usize) {
            Some(Some(new_index)) => AnchorRemap::Kept(*new_index),
            Some(None) => AnchorRemap::Removed,
            // Past the row's last entity (anchor >= entity count): a trailing
            // anchor. Re-seating it just past the kept set keeps
            // `emit_instance`'s `anchor >= entity_count` trailing
            // classification intact. (The row's *last* entity itself is
            // `Some(..)` above — see the row-end motion rule below.)
            None => AnchorRemap::Trailing(kept_count),
        };

        // Row-end motion event (packet 58 review finding F1). The
        // `LayerStageCommit::PathOptimization` arm of `apply`
        // (`crates/slicer-runtime/src/layer_executor.rs`) anchors every deferred
        // retract and z-hop at `ordered_entities.len() - 1`; under by-object
        // that reads as "whichever object owns the row's last entity", but the
        // event is the row's layer-change retract/lift, so each instance's copy
        // carries it re-seated at its own last kept entity. `kept` is non-empty
        // (checked above), and if the row's last entity is kept it is the last
        // kept entity, so this agrees with `remap` for the owner.
        let row_last = (layer.ordered_entities.len() - 1) as u32;
        let last_kept = kept_count - 1;

        let tool_changes = layer
            .tool_changes
            .iter()
            .filter_map(|tc| match remap(tc.after_entity_index) {
                AnchorRemap::Kept(after_entity_index) => Some(slicer_ir::ToolChange {
                    after_entity_index,
                    from_tool: tc.from_tool,
                    to_tool: tc.to_tool,
                }),
                // A trailing/removed tool change can never fire: the entity
                // loop looks the anchor up by a live entity index.
                AnchorRemap::Trailing(_) | AnchorRemap::Removed => None,
            })
            .collect();

        let z_hops = layer
            .z_hops
            .iter()
            .filter_map(|zh| {
                if zh.after_entity_index == row_last {
                    return Some(slicer_ir::ZHop {
                        after_entity_index: last_kept,
                        hop_height: zh.hop_height,
                    });
                }
                match remap(zh.after_entity_index) {
                    AnchorRemap::Kept(after_entity_index) => Some(slicer_ir::ZHop {
                        after_entity_index,
                        hop_height: zh.hop_height,
                    }),
                    AnchorRemap::Trailing(_) | AnchorRemap::Removed => None,
                }
            })
            .collect();

        let retracts = layer
            .retracts
            .iter()
            .filter_map(|retract| {
                if retract.after_entity_index == row_last {
                    return Some(slicer_ir::TravelRetract {
                        after_entity_index: last_kept,
                        ..retract.clone()
                    });
                }
                match remap(retract.after_entity_index) {
                    AnchorRemap::Kept(after_entity_index) => Some(slicer_ir::TravelRetract {
                        after_entity_index,
                        ..retract.clone()
                    }),
                    AnchorRemap::Trailing(_) | AnchorRemap::Removed => None,
                }
            })
            .collect();

        // Row-level annotation (packet 58 review ruling 2, narrowed by review
        // finding N1): only the FIRST anchor-0 annotation of the row is the
        // layer duty, copied into every instance's copy of the row at anchor 0.
        // Production's writer is `FinalizationOutputBuilder::push_fan_speed`
        // (`crates/slicer-sdk/src/traits.rs`), called once per row by
        // `PartCooling::run_finalization`
        // (`modules/core-modules/part-cooling/src/lib.rs`) before any overhang
        // bump/restore `push_annotation` for that row; `annotations` keeps that
        // push order (see the function doc), so "first" is the producer's order.
        // Every later anchor-0 annotation is a bump or restore anchored at
        // `entity_idx - 1` (or 0 when the bridge run starts at row index 0 or 1)
        // — entity-relative, not row-level — so it remaps like any other anchor.
        // Copying it too would hand every other instance the bridge-fan speed
        // while its restore is dropped as another object's anchor.
        let mut row_level_annotation_taken = false;
        let annotations = layer
            .annotations
            .iter()
            .filter_map(|annotation| {
                if annotation.after_entity_index == 0 && !row_level_annotation_taken {
                    row_level_annotation_taken = true;
                    return Some(slicer_ir::LayerAnnotation {
                        after_entity_index: 0,
                        kind: annotation.kind.clone(),
                    });
                }
                match remap(annotation.after_entity_index) {
                    AnchorRemap::Kept(after_entity_index)
                    | AnchorRemap::Trailing(after_entity_index) => {
                        Some(slicer_ir::LayerAnnotation {
                            after_entity_index,
                            kind: annotation.kind.clone(),
                        })
                    }
                    // The anchored entity belongs to another object: the
                    // annotation describes that object's path, so it is
                    // dropped.
                    AnchorRemap::Removed => None,
                }
            })
            .collect();

        let kept_ids: std::collections::HashSet<u64> =
            entities.iter().map(|entity| entity.entity_id).collect();
        let travel_moves = layer
            .travel_moves
            .iter()
            .filter(|travel| kept_ids.contains(&travel.entity_id))
            .cloned()
            .collect();
        let speed_profiles = layer
            .speed_profiles
            .iter()
            .filter(|profile| kept_ids.contains(&profile.entity_id))
            .cloned()
            .collect();
        let support_entity_identities = layer
            .support_entity_identities
            .iter()
            .filter(|identity| kept_ids.contains(&identity.entity_id))
            .cloned()
            .collect();
        let point_annotations = layer
            .point_annotations
            .iter()
            .filter(|annotation| kept_ids.contains(&annotation.entity_id))
            .cloned()
            .collect();

        rows.push(LayerCollectionIR {
            schema_version: layer.schema_version,
            global_layer_index: layer.global_layer_index,
            z: layer.z,
            ordered_entities: entities,
            support_entity_identities,
            tool_changes,
            z_hops,
            annotations,
            retracts,
            travel_moves,
            speed_profiles,
            point_annotations,
        });
    }
    rows
}

/// Apply cross-layer tool rotation to entity order.
///
/// The WASM path-optimization module always orders entity clusters in ascending
/// tool order (it cannot carry cross-layer state — see packet 58 tool-rotation scheduling contract follow-up (iii),
/// H1). This function post-processes `LayerCollectionIR` entries in layer-index
/// order to rotate each layer's clusters so the first cluster's tool matches the
/// previous layer's ending tool. This avoids a redundant `T0` tool-change at the
/// start of nearly every layer when the previous layer ended on a non-zero tool.
///
/// Recomputes `tool_changes` from the new entity order and remaps all
/// index-anchored data (`z_hops`, `retracts`, `annotations`).
///
/// Under `print_sequence = "by object"` this is applied to each instance's own
/// partitioned row set (`DefaultGCodeEmitter::emit_from_reconciled_layers`), so
/// the `prev_ending_tool` carry starts fresh at every object — canonical
/// re-plans `ToolOrdering` per object in `GCode::_do_export`
/// (`src/libslic3r/GCode.cpp`). It must not also run over the whole-print
/// vector in that mode: doing so would chain the previous instance's ending
/// tool into the next instance's first layer and defeat the per-instance reset.
fn apply_cross_layer_tool_rotation(layers: &mut [LayerCollectionIR]) {
    if layers.is_empty() {
        return;
    }

    let mut prev_ending_tool: Option<u32> = None;

    for layer in layers.iter_mut() {
        if layer.ordered_entities.is_empty() {
            continue;
        }

        let first_tool = layer.ordered_entities[0].tool_index;

        if let Some(prev_tool) = prev_ending_tool {
            if prev_tool != first_tool {
                if let Some(mut start) = layer
                    .ordered_entities
                    .iter()
                    .position(|e| e.tool_index == prev_tool)
                {
                    let mut end = start;
                    while end < layer.ordered_entities.len()
                        && layer.ordered_entities[end].tool_index == prev_tool
                    {
                        end += 1;
                    }

                    // A lock is an atomic authored sequence. If the tool
                    // cluster touches any member, rotate the complete block.
                    // Iterate to a fixpoint: a locked block may itself touch
                    // another locked block, so the cluster range must extend
                    // transitively. The range bounds are recomputed in a
                    // separate pass and applied only between iterations, so
                    // they are never mutated inside the loop that ranges over
                    // them.
                    loop {
                        let mut new_start = start;
                        let mut new_end = end;
                        for i in start..end {
                            let Some(lock) = layer.ordered_entities[i].path.order_lock else {
                                continue;
                            };
                            let mut block_start = i;
                            while block_start > 0
                                && layer.ordered_entities[block_start - 1].path.order_lock
                                    == Some(lock)
                            {
                                block_start -= 1;
                            }
                            let mut block_end = i + 1;
                            while block_end < layer.ordered_entities.len()
                                && layer.ordered_entities[block_end].path.order_lock == Some(lock)
                            {
                                block_end += 1;
                            }
                            if block_start < new_start {
                                new_start = block_start;
                            }
                            if block_end > new_end {
                                new_end = block_end;
                            }
                        }
                        if new_start == start && new_end == end {
                            break;
                        }
                        start = new_start;
                        end = new_end;
                    }

                    let n = layer.ordered_entities.len();
                    let mut new_order: Vec<usize> = Vec::with_capacity(n);
                    new_order.extend(start..end);
                    new_order.extend(0..start);
                    new_order.extend(end..n);
                    apply_layer_entity_order(layer, &new_order);
                }
            }
        }

        prev_ending_tool = layer.ordered_entities.last().map(|e| e.tool_index);
    }
}

/// Reorder one layer's entities to `new_order` (new position -> old index),
/// recomputing `tool_changes` and remapping the index-anchored side tables
/// (`z_hops`, `retracts`, `annotations`).
///
/// Shared by cross-layer tool rotation and the print-sequence sort so both
/// stages use the same tool-change recompute and anchor-remap tail. An identity
/// permutation is a no-op, preserving every byte of the pre-packet baseline.
fn apply_layer_entity_order(layer: &mut LayerCollectionIR, new_order: &[usize]) {
    let n = layer.ordered_entities.len();
    if new_order.len() != n
        || new_order
            .iter()
            .enumerate()
            .all(|(new_idx, &old_idx)| new_idx == old_idx)
    {
        return;
    }

    let mut old_to_new = vec![0usize; n];
    for (new_idx, &old_idx) in new_order.iter().enumerate() {
        old_to_new[old_idx] = new_idx;
    }

    let old_entities = std::mem::take(&mut layer.ordered_entities);
    let mut slots: Vec<Option<PrintEntity>> = old_entities.into_iter().map(Some).collect();
    layer.ordered_entities = new_order
        .iter()
        .map(|&old_idx| {
            slots[old_idx]
                .take()
                .expect("new_order must be a permutation of entity indices")
        })
        .collect();

    let mut new_tcs: Vec<slicer_ir::ToolChange> = Vec::new();
    for i in 0..layer.ordered_entities.len().saturating_sub(1) {
        let tool_i = layer.ordered_entities[i].tool_index;
        let tool_next = layer.ordered_entities[i + 1].tool_index;
        if tool_i != tool_next {
            new_tcs.push(slicer_ir::ToolChange {
                after_entity_index: i as u32,
                from_tool: tool_i,
                to_tool: tool_next,
            });
        }
    }
    layer.tool_changes = new_tcs;

    for zh in &mut layer.z_hops {
        let old_idx = zh.after_entity_index as usize;
        if let Some(&new_idx) = old_to_new.get(old_idx) {
            zh.after_entity_index = new_idx as u32;
        }
    }
    for r in &mut layer.retracts {
        let old_idx = r.after_entity_index as usize;
        if let Some(&new_idx) = old_to_new.get(old_idx) {
            r.after_entity_index = new_idx as u32;
        }
    }
    for ann in &mut layer.annotations {
        let old_idx = ann.after_entity_index as usize;
        if let Some(&new_idx) = old_to_new.get(old_idx) {
            ann.after_entity_index = new_idx as u32;
        }
    }
}

/// Stable tool-order permutation for one layer under a print-sequence list
/// (`first_layer_print_sequence` / `other_layers_print_sequence`).
///
/// Returns a new-order permutation (`new_order[new_idx] = old_idx`) over
/// `PrintEntity.tool_index`. Entities carrying a `path.order_lock` tag stay
/// pinned at their authored indices (ADR-0062 locked blocks never split or
/// interleave); unlocked entities are stable-partitioned by tool in sequence
/// order, with tools absent from `seq` trailing in their original relative
/// order. Pure reorder: no geometry or entity fields are touched.
fn sort_layer_tools_by_sequence(entities: &[PrintEntity], seq: &[u32]) -> Vec<usize> {
    let n = entities.len();
    let mut order: Vec<Option<usize>> = vec![None; n];
    let mut unlocked: Vec<(usize, usize)> = Vec::new();
    for (old_idx, entity) in entities.iter().enumerate() {
        if entity.path.order_lock.is_some() {
            order[old_idx] = Some(old_idx);
        } else {
            let rank = seq
                .iter()
                .position(|&tool| tool == entity.tool_index)
                .unwrap_or(seq.len());
            unlocked.push((rank, old_idx));
        }
    }
    unlocked.sort_by_key(|&(rank, old_idx)| (rank, old_idx));
    let mut unlocked = unlocked.into_iter();
    for slot in &mut order {
        if slot.is_none() {
            *slot = Some(
                unlocked
                    .next()
                    .expect("unlocked entity count matches empty slots")
                    .1,
            );
        }
    }
    order
        .into_iter()
        .map(|slot| slot.expect("every layer position is filled"))
        .collect()
}

/// Whether `other_layers_print_sequence` covers the 0-based layer index
/// `layer_idx`.
///
/// Layer 0 is never covered by the other-layers sequence. Layers >= 1 are
/// covered while `nums > 0` and `(layer_idx - 1) / seq_len < nums` — the first
/// `nums` full cycles of `seq_len` layers after layer 0 (DEV-258(b)). An empty
/// sequence or zero count covers nothing.
fn other_layer_covered(layer_idx: usize, seq_len: usize, nums: u32) -> bool {
    if layer_idx == 0 || seq_len == 0 || nums == 0 {
        return false;
    }
    (layer_idx - 1) / seq_len < nums as usize
}

/// Number of distinct tools present in one layer's entity list.
fn distinct_tool_count(entities: &[PrintEntity]) -> usize {
    entities
        .iter()
        .map(|entity| entity.tool_index)
        .collect::<BTreeSet<_>>()
        .len()
}

/// Apply the print-sequence trio to by-layer emission order.
///
/// Layer 0 re-sorts by `first_layer_print_sequence` only when the list is at
/// least as long as the layer's distinct tool set (canonical
/// `apply_first_layer_order` ignore-condition). Layers >= 1 re-sort by
/// `other_layers_print_sequence` while covered by `nums` full cycles. Runs
/// after `apply_cross_layer_tool_rotation` so explicit user order is
/// authoritative over the port-internal rotation; no geometry is touched.
fn apply_print_sequence_ordering(
    layers: &mut [LayerCollectionIR],
    config: &ResolvedConfig,
) -> Result<(), GCodeEmitError> {
    let first_sequence = config
        .first_layer_print_sequence()
        .map_err(|error| GCodeEmitError::Config(error.to_string()))?;
    let other_sequence = config
        .other_layers_print_sequence()
        .map_err(|error| GCodeEmitError::Config(error.to_string()))?;
    let other_nums = config
        .other_layers_print_sequence_nums()
        .map_err(|error| GCodeEmitError::Config(error.to_string()))?;

    for layer in layers.iter_mut() {
        if layer.ordered_entities.is_empty() {
            continue;
        }
        let layer_index = layer.global_layer_index as usize;
        let sequence = if layer_index == 0 {
            if first_sequence.len() < distinct_tool_count(&layer.ordered_entities) {
                continue;
            }
            &first_sequence
        } else if other_layer_covered(layer_index, other_sequence.len(), other_nums) {
            &other_sequence
        } else {
            continue;
        };
        let new_order = sort_layer_tools_by_sequence(&layer.ordered_entities, sequence);
        apply_layer_entity_order(layer, &new_order);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

    // ── apply_cross_layer_tool_rotation regression tests (packet 58 tool-rotation scheduling contract (iii)) ──
    //
    // The function rotates each layer's first cluster to match the previous
    // layer's ending tool, suppressing redundant T<n> emissions at layer
    // boundaries. These tests cover the contract directly (the function is
    // pure Rust; no WASM boundary).

    fn tool_entity(entity_id: u64, layer: u32, tool: u32) -> slicer_ir::PrintEntity {
        slicer_ir::PrintEntity {
            entity_id,
            // exhaustive: this test intentionally pins the path defaults.
            path: slicer_ir::ExtrusionPath3D {
                points: vec![slicer_ir::Point3WithWidth {
                    x: 0.0,
                    y: 0.0,
                    z: 0.2 * layer as f32,
                    width: 0.4,
                    flow_factor: 1.0,
                    ..Default::default()
                }],
                role: slicer_ir::ExtrusionRole::OuterWall,
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            },
            tool_index: tool,
            region_key: slicer_ir::RegionKey {
                global_layer_index: layer,
                object_id: "obj".to_string(),
                region_id: tool as u64,
                variant_chain: Vec::new(),
            },
            ..print_entity_base(slicer_ir::ExtrusionRole::OuterWall)
        }
    }

    fn layer_with_tools(layer_index: u32, tools: &[u32]) -> slicer_ir::LayerCollectionIR {
        let entities: Vec<_> = tools
            .iter()
            .enumerate()
            .map(|(i, &t)| tool_entity((i + 1) as u64, layer_index, t))
            .collect();
        let mut tcs = Vec::new();
        for i in 0..entities.len().saturating_sub(1) {
            let from = entities[i].tool_index;
            let to = entities[i + 1].tool_index;
            if from != to {
                tcs.push(slicer_ir::ToolChange {
                    after_entity_index: i as u32,
                    from_tool: from,
                    to_tool: to,
                });
            }
        }
        slicer_ir::LayerCollectionIR {
            global_layer_index: layer_index,
            z: 0.2 * (layer_index + 1) as f32,
            ordered_entities: entities,
            tool_changes: tcs,
            ..Default::default()
        }
    }

    /// A locked block spanning two tools moves as one: when the tool-1 cluster
    /// rotates to the front, the tool-2 entity locked to it comes along, giving
    /// [1, 2, 0] rather than the cluster-only [1, 0, 2].
    #[test]
    fn order_lock_tool_rotation_preserves_block() {
        let layer0 = layer_with_tools(0, &[0, 1]); // ends on tool 1
        let mut layer1 = layer_with_tools(1, &[0, 1, 2]);
        layer1.ordered_entities[1].path.order_lock = Some(9);
        layer1.ordered_entities[2].path.order_lock = Some(9);
        // ADR-0062: a lock tag binds paths within one (layer, object, region).
        layer1.ordered_entities[2].region_key = layer1.ordered_entities[1].region_key.clone();
        let mut layers = vec![layer0, layer1];

        apply_cross_layer_tool_rotation(&mut layers);

        let order: Vec<(u32, u64)> = layers[1]
            .ordered_entities
            .iter()
            .map(|e| (e.tool_index, e.entity_id))
            .collect();
        assert_eq!(order, vec![(1, 2), (2, 3), (0, 1)]);
    }

    /// Part C: a `tool_config:<idx>:retract_length` override is applied at emit
    /// time for that tool, while other tools fall back to the global value. The
    /// emitter is the only place the entity's tool is known, so per-tool config
    /// composes here (not at region-mapping).
    #[test]
    fn per_tool_config_overrides_retract_length() {
        let global = ResolvedConfig {
            retract_length: 2.0,
            ..ResolvedConfig::default()
        };
        let tool1 = ResolvedConfig {
            retract_length: 6.5,
            ..ResolvedConfig::default()
        };
        let tool_configs = std::collections::BTreeMap::from([(1u32, tool1)]);
        let emitter = DefaultGCodeEmitter::new("test".into())
            .with_resolved_config(global)
            .with_tool_configs(tool_configs);

        assert_eq!(
            emitter.retract_length_for_tool(1),
            6.5,
            "tool 1 must use its per-tool retract_length override"
        );
        assert_eq!(
            emitter.retract_length_for_tool(0),
            2.0,
            "tool 0 has no override and must fall back to the global retract_length"
        );
    }

    /// Empty layer list and single-layer input must not panic or rotate.
    #[test]
    fn apply_cross_layer_tool_rotation_handles_empty_and_singleton() {
        // Empty: must return without panicking.
        let mut empty: Vec<slicer_ir::LayerCollectionIR> = Vec::new();
        apply_cross_layer_tool_rotation(&mut empty);

        // Singleton: nothing to rotate against; layer left intact.
        let original = layer_with_tools(0, &[0, 0, 1, 1]);
        let mut singleton = vec![original.clone()];
        apply_cross_layer_tool_rotation(&mut singleton);
        assert_eq!(
            singleton[0]
                .ordered_entities
                .iter()
                .map(|e| e.region_key.region_id)
                .collect::<Vec<_>>(),
            original
                .ordered_entities
                .iter()
                .map(|e| e.region_key.region_id)
                .collect::<Vec<_>>(),
            "single layer must not be rotated"
        );
        assert_eq!(
            singleton[0].tool_changes.len(),
            original.tool_changes.len(),
            "tool_changes must be preserved for singleton input"
        );
    }

    /// Golden case: layer 0 ends on tool 2; layer 1 starts in ascending order
    /// [0, 1, 2, 3]. The tool-2 cluster in layer 1 must rotate to the front,
    /// producing [2, 0, 1, 3], and tool_changes for layer 1 must be recomputed
    /// to reflect the new order (so the first transition is 2→0 at index 0,
    /// not the redundant 0-leads layer-boundary emission).
    #[test]
    fn apply_cross_layer_tool_rotation_rotates_matching_cluster_to_front() {
        // Layer 0 ends on tool 2.
        let layer0 = layer_with_tools(0, &[0, 0, 1, 2, 2]);
        // Layer 1 in ascending tool order — one entity per tool.
        let layer1 = layer_with_tools(1, &[0, 1, 2, 3]);
        let mut layers = vec![layer0, layer1];

        apply_cross_layer_tool_rotation(&mut layers);

        let new_tools: Vec<u64> = layers[1]
            .ordered_entities
            .iter()
            .map(|e| e.region_key.region_id)
            .collect();
        assert_eq!(
            new_tools,
            vec![2u64, 0, 1, 3],
            "layer 1's tool-2 cluster (single entity) must rotate to position 0"
        );

        // Recomputed tool_changes must reflect the new order: 2→0 at idx 0,
        // 0→1 at idx 1, 1→3 at idx 2.
        let new_tcs: Vec<(u32, u32, u32)> = layers[1]
            .tool_changes
            .iter()
            .map(|tc| (tc.after_entity_index, tc.from_tool, tc.to_tool))
            .collect();
        assert_eq!(new_tcs, vec![(0, 2, 0), (1, 0, 1), (2, 1, 3)]);
    }

    /// When layer N's ending tool already matches layer N+1's leading tool,
    /// no rotation occurs and the layer's data is identical to its input.
    #[test]
    fn apply_cross_layer_tool_rotation_noop_when_tool_already_matches() {
        let layer0 = layer_with_tools(0, &[0, 1, 1]); // ends on 1
        let layer1 = layer_with_tools(1, &[1, 2, 3]); // starts with 1
        let original_layer1 = layer1.clone();
        let mut layers = vec![layer0, layer1];

        apply_cross_layer_tool_rotation(&mut layers);

        let after: Vec<u64> = layers[1]
            .ordered_entities
            .iter()
            .map(|e| e.region_key.region_id)
            .collect();
        let before: Vec<u64> = original_layer1
            .ordered_entities
            .iter()
            .map(|e| e.region_key.region_id)
            .collect();
        assert_eq!(
            after, before,
            "matching boundary tool must not trigger rotation"
        );
        assert_eq!(layers[1].tool_changes, original_layer1.tool_changes);
    }

    /// Rotation must remap every positional anchor: z_hops, retracts, and
    /// annotations. Layer 1: [0, 1, 2] with a ZHop after index 0 and a
    /// TravelRetract after index 1; layer 0 ends on tool 2. After rotation
    /// layer 1 becomes [2, 0, 1]; old_to_new[0]=1, old_to_new[1]=2,
    /// old_to_new[2]=0; so the ZHop's anchor moves 0 → 1 and the retract's
    /// anchor moves 1 → 2.
    #[test]
    fn apply_cross_layer_tool_rotation_remaps_zhops_retracts_annotations() {
        let layer0 = layer_with_tools(0, &[2, 2]); // ends on tool 2
        let mut layer1 = layer_with_tools(1, &[0, 1, 2]);
        layer1.z_hops = vec![slicer_ir::ZHop {
            after_entity_index: 0,
            hop_height: 0.3,
        }];
        layer1.retracts = vec![slicer_ir::TravelRetract {
            after_entity_index: 1,
            length: 0.8,
            speed: 1800.0,
            ..Default::default()
        }];
        layer1.annotations = vec![slicer_ir::LayerAnnotation {
            after_entity_index: 2,
            kind: slicer_ir::LayerAnnotationKind::Comment("hello".to_string()),
        }];

        let mut layers = vec![layer0, layer1];
        apply_cross_layer_tool_rotation(&mut layers);

        let new_tools: Vec<u64> = layers[1]
            .ordered_entities
            .iter()
            .map(|e| e.region_key.region_id)
            .collect();
        assert_eq!(new_tools, vec![2u64, 0, 1]);

        assert_eq!(
            layers[1].z_hops[0].after_entity_index, 1,
            "ZHop anchor must remap from old 0 to new 1"
        );
        assert_eq!(
            layers[1].retracts[0].after_entity_index, 2,
            "TravelRetract anchor must remap from old 1 to new 2"
        );
        assert_eq!(
            layers[1].annotations[0].after_entity_index, 0,
            "Annotation anchor must remap from old 2 to new 0"
        );
    }

    // ── print-sequence ordering kernel unit tests (packet orca-feature-gaps_41) ──

    #[test]
    fn sort_layer_tools_by_sequence_orders_present_tools_and_trails_absent() {
        let entities = layer_with_tools(0, &[0, 1, 2, 0, 1, 3]).ordered_entities;
        let order = sort_layer_tools_by_sequence(&entities, &[1, 0]);
        assert_eq!(
            order,
            vec![1, 4, 0, 3, 2, 5],
            "tool-1 entities then tool-0 entities, absent tools 2/3 trailing in authored order"
        );
        let empty: Vec<slicer_ir::PrintEntity> = Vec::new();
        assert!(
            sort_layer_tools_by_sequence(&empty, &[1, 0]).is_empty(),
            "empty layer has empty permutation"
        );
        let identity = sort_layer_tools_by_sequence(&entities, &[]);
        assert_eq!(
            identity,
            (0..entities.len()).collect::<Vec<_>>(),
            "empty sequence leaves authored order unchanged"
        );
    }

    #[test]
    fn sort_layer_tools_by_sequence_pins_locked_entities_at_authored_indices() {
        let mut entities = layer_with_tools(0, &[0, 1, 2, 0, 1, 3]).ordered_entities;
        entities[2].path.order_lock = Some(7);
        let order = sort_layer_tools_by_sequence(&entities, &[1, 0]);
        assert_eq!(
            order,
            vec![1, 4, 2, 0, 3, 5],
            "locked entity 2 stays pinned at index 2 while unlocked entities sort around it"
        );
        assert_eq!(order[2], 2, "locked entity stays at its authored index");
    }

    #[test]
    fn other_layer_covered_covers_first_n_cycles_only() {
        // seq_len 2, nums 2 -> layers 1..=4 covered, 5+ not.
        for (layer, expected) in [
            (0, false),
            (1, true),
            (2, true),
            (3, true),
            (4, true),
            (5, false),
            (100, false),
        ] {
            assert_eq!(
                other_layer_covered(layer, 2, 2),
                expected,
                "layer {layer} coverage at len=2 nums=2"
            );
        }
        assert!(!other_layer_covered(1, 2, 0), "nums=0 covers nothing");
        assert!(
            !other_layer_covered(1, 0, 2),
            "empty sequence covers nothing"
        );
        assert!(other_layer_covered(1, 1, 2) && other_layer_covered(2, 1, 2));
        assert!(!other_layer_covered(3, 1, 2));
    }

    #[test]
    fn apply_print_sequence_ordering_recomputes_tool_changes_and_remaps_anchors() {
        let mut layer = layer_with_tools(0, &[0, 0, 1, 1]);
        layer.z_hops = vec![slicer_ir::ZHop {
            after_entity_index: 0,
            hop_height: 0.3,
        }];
        layer.retracts = vec![slicer_ir::TravelRetract {
            after_entity_index: 3,
            length: 0.8,
            speed: 1800.0,
            ..Default::default()
        }];
        layer.annotations = vec![slicer_ir::LayerAnnotation {
            after_entity_index: 1,
            kind: slicer_ir::LayerAnnotationKind::Comment("seq".to_string()),
        }];
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "first_layer_print_sequence".to_string(),
            slicer_ir::ConfigValue::List(vec![
                slicer_ir::ConfigValue::Float(1.0),
                slicer_ir::ConfigValue::Float(0.0),
            ]),
        );
        let mut layers = vec![layer];
        apply_print_sequence_ordering(&mut layers, &config).expect("valid sequence config");
        let tools: Vec<u32> = layers[0]
            .ordered_entities
            .iter()
            .map(|entity| entity.tool_index)
            .collect();
        assert_eq!(tools, vec![1, 1, 0, 0], "sequence sorts tool 1 first");
        let tcs: Vec<(u32, u32, u32)> = layers[0]
            .tool_changes
            .iter()
            .map(|tc| (tc.after_entity_index, tc.from_tool, tc.to_tool))
            .collect();
        assert_eq!(
            tcs,
            vec![(1, 1, 0)],
            "tool_changes recompute from the sorted entity order"
        );
        // Old index -> new index: 0->2, 1->3, 2->0, 3->1.
        assert_eq!(layers[0].z_hops[0].after_entity_index, 2);
        assert_eq!(layers[0].retracts[0].after_entity_index, 1);
        assert_eq!(layers[0].annotations[0].after_entity_index, 3);
    }

    #[test]
    fn apply_print_sequence_ordering_rejects_malformed_sequence_config() {
        let mut layer = layer_with_tools(0, &[0, 1]);
        layer.ordered_entities[0].path.order_lock = Some(1);
        let mut config = ResolvedConfig::default();
        config.extensions.insert(
            "first_layer_print_sequence".to_string(),
            slicer_ir::ConfigValue::List(vec![slicer_ir::ConfigValue::Float(-1.0)]),
        );
        let mut layers = vec![layer];
        let error = apply_print_sequence_ordering(&mut layers, &config)
            .expect_err("negative sequence entry must fail emission");
        assert!(
            matches!(error, GCodeEmitError::Config(_)),
            "malformed sequence config must surface as GCodeEmitError::Config, got {error:?}"
        );
        assert!(
            error.to_string().contains("first_layer_print_sequence"),
            "configuration error must name the key, got {error}"
        );
    }

    #[test]
    fn simplify_and_prune_indices_matches_legacy_helpers() {
        use slicer_ir::{drop_short_segments_mm, simplify_polyline_mm, Point3WithWidth};

        let pts: Vec<Point3WithWidth> = vec![
            (0.0, 0.0),
            (0.005, 0.001),
            (1.0, 0.002),
            (2.0, 0.0),
            (2.01, 0.01),
            (2.0, 3.0),
            (1.5, 3.005),
            (0.0, 3.0),
            (0.0, 0.0),
        ]
        .into_iter()
        .map(|(x, y)| Point3WithWidth {
            x,
            y,
            z: 0.2,
            width: 0.4,
            ..Default::default()
        })
        .collect();

        let xy: Vec<(f32, f32)> = pts.iter().map(|p| (p.x, p.y)).collect();
        let mut keep_buf = Vec::new();
        let mut stack_buf = Vec::new();
        let mut out_idx = Vec::new();

        for (tol, min_len, is_travel) in [
            (0.0, 0.0, false),
            (0.025, 0.0, false),
            (0.0, 0.05, false),
            (0.025, 0.05, false),
            (0.025, 0.05, true),
        ] {
            let legacy_dp = if tol > 0.0 {
                simplify_polyline_mm(&xy, tol)
            } else {
                xy.clone()
            };
            let legacy_pruned = if min_len > 0.0 && !is_travel {
                drop_short_segments_mm(&legacy_dp, min_len)
            } else {
                legacy_dp
            };
            simplify_and_prune_indices(
                &pts,
                tol,
                min_len,
                is_travel,
                &mut keep_buf,
                &mut stack_buf,
                &mut out_idx,
            );
            let got_xy: Vec<(f32, f32)> = out_idx.iter().map(|&i| (pts[i].x, pts[i].y)).collect();
            assert_eq!(
                got_xy, legacy_pruned,
                "mismatch for tol={tol}, min_len={min_len}, is_travel={is_travel}"
            );
        }
    }

    /// One layer row holding a single two-point outer-wall entity.
    fn instance_layer(
        layer_index: u32,
        z: f32,
        entity_id: u64,
        object: &str,
        x: f32,
        tool: u32,
    ) -> slicer_ir::LayerCollectionIR {
        let point = |px: f32| slicer_ir::Point3WithWidth {
            x: px,
            y: 0.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        };
        let entity = slicer_ir::PrintEntity {
            entity_id,
            path: slicer_ir::ExtrusionPath3D {
                points: vec![point(x), point(x + 1.0)],
                ..extrusion_path3d_base(slicer_ir::ExtrusionRole::OuterWall)
            },
            tool_index: tool,
            region_key: slicer_ir::RegionKey {
                global_layer_index: layer_index,
                object_id: object.to_string(),
                region_id: tool as u64,
                variant_chain: Vec::new(),
            },
            ..print_entity_base(slicer_ir::ExtrusionRole::OuterWall)
        };
        slicer_ir::LayerCollectionIR {
            global_layer_index: layer_index,
            z,
            ordered_entities: vec![entity],
            ..Default::default()
        }
    }

    /// Packet 58 step 2: the per-instance seam is callable with a **filtered**
    /// row set. `emit_instance` must walk exactly the rows it is handed (so a
    /// by-object driver can give it one object's partition) and carry the
    /// print-wide state — active tool, filament totals, E position — across
    /// calls.
    #[test]
    fn emit_instance_walks_only_its_rows_and_carries_state_across_instances() {
        let emitter = DefaultGCodeEmitter::new("instance-seam-test".to_string());
        // Object A contributes two rows on T0; object B one row on T1.
        let rows_a = vec![
            instance_layer(0, 0.2, 1, "object-a", 10.0, 0),
            instance_layer(1, 0.4, 2, "object-a", 10.0, 0),
        ];
        let rows_b = vec![instance_layer(2, 0.6, 3, "object-b", 30.0, 1)];

        let mut commands: Vec<GCodeCommand> = Vec::new();
        let mut state = EmitState::new(&ResolvedConfig::default());

        let summary_a = emitter
            .emit_instance(&rows_a, &mut commands, &mut state, None, false)
            .expect("instance A");
        assert_eq!(
            summary_a.emitted_rows, 2,
            "instance A must report its own two rows"
        );
        assert_eq!(
            summary_a.max_printed_z,
            Some(0.4),
            "instance A's peak Z is its own top row"
        );

        // The second point of each entity is the extruding move (`x + 1.0`).
        let extruding_xs: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    x: Some(x),
                    e: Some(_),
                    ..
                } => Some(*x),
                _ => None,
            })
            .collect();
        assert_eq!(
            extruding_xs,
            vec![11.0, 11.0],
            "instance A must emit only its own rows; object B's x = 31.0 must not appear"
        );
        let layer_changes = commands
            .iter()
            .filter(
                |command| matches!(command, GCodeCommand::Raw { text } if text == ";LAYER_CHANGE"),
            )
            .count();
        assert_eq!(
            layer_changes, 2,
            "two rows must emit two ;LAYER_CHANGE markers"
        );

        // Object B's tool (T1) differs from the tool the print ended on (T0),
        // so the layer-boundary reset on the second call commands one tool
        // change, and both tools land in the same filament map.
        let summary_b = emitter
            .emit_instance(&rows_b, &mut commands, &mut state, None, false)
            .expect("instance B");
        assert_eq!(summary_b.emitted_rows, 1);
        assert_eq!(summary_b.max_printed_z, Some(0.6));
        assert_eq!(
            state.current_tool, 1,
            "the active tool carries across calls"
        );
        assert_eq!(state.prev_layer_z, Some(0.6));
        assert!(
            state.filament_per_tool.contains_key(&0) && state.filament_per_tool.contains_key(&1),
            "both instances' tools must accumulate in one filament map, got {:?}",
            state.filament_per_tool.keys().collect::<Vec<_>>()
        );
        let tool_changes: Vec<(u32, u32)> = commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::ToolChange { from, to, .. } => Some((*from, *to)),
                _ => None,
            })
            .collect();
        assert_eq!(
            tool_changes,
            vec![(0, 1)],
            "the second instance must switch from the carried tool to its own"
        );
        assert!(
            state.e_position > 0.0,
            "the E position must accumulate across instances"
        );
    }

    #[test]
    fn width_comments_emit_on_change_and_deduplicate() {
        let entity = |id: u64, role: ExtrusionRole, width: f32, x0: f32| {
            let point = |px: f32| slicer_ir::Point3WithWidth {
                x: px,
                y: 0.0,
                z: 0.2,
                width,
                flow_factor: 1.0,
                ..Default::default()
            };
            slicer_ir::PrintEntity {
                entity_id: id,
                path: slicer_ir::ExtrusionPath3D {
                    points: vec![point(x0), point(x0 + 5.0)],
                    ..extrusion_path3d_base(role.clone())
                },
                region_key: slicer_ir::RegionKey {
                    global_layer_index: 0,
                    object_id: "obj".to_string(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                ..print_entity_base(role)
            }
        };
        let layer = slicer_ir::LayerCollectionIR {
            global_layer_index: 0,
            z: 0.2,
            ordered_entities: vec![
                entity(1, ExtrusionRole::OuterWall, 0.42, 0.0),
                entity(2, ExtrusionRole::InnerWall, 0.42, 10.0),
                entity(3, ExtrusionRole::Ironing, 0.40, 20.0),
            ],
            ..Default::default()
        };
        let emitter = DefaultGCodeEmitter::new("width-tag-test".to_string());
        let mut commands = Vec::new();
        let mut state = EmitState::new(&emitter.resolved_config);
        emitter
            .emit_instance(&[layer], &mut commands, &mut state, None, false)
            .expect("emit");
        let width_tags: Vec<&str> = commands
            .iter()
            .filter_map(|cmd| match cmd {
                GCodeCommand::Raw { text } if text.starts_with(";WIDTH:") => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            width_tags,
            vec![";WIDTH:0.42", ";WIDTH:0.4"],
            "expected ;WIDTH: on first entity and on width change, deduplicated across same-width entities"
        );
    }
}
