// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/WipeTower.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Wipe tower module for multi-material tool change purge/prime paths.
//!
//! Runs in the `PostPass::LayerFinalization` stage, operating on the full
//! set of `LayerCollectionIR` outputs after per-layer processing completes.
//! For each tool change, generates rectilinear purge scan lines within a
//! configurable rectangular region.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::{BTreeMap, BTreeSet};

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, Point3WithWidth, PrintEntity,
    RegionKey,
};
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

/// Default layer height used when layer height cannot be inferred from
/// adjacent layers.
const DEFAULT_LAYER_HEIGHT: f32 = 0.2;

/// Canonical `wipe_tower_bridging` default (`PrintConfig.cpp`), in mm.
const DEFAULT_WIPE_TOWER_BRIDGING: f32 = 10.0;

/// Canonical `prime_tower_brim_width` default (`PrintConfig.cpp`), in mm.
const DEFAULT_PRIME_TOWER_BRIM_WIDTH: f32 = 3.0;

/// Canonical `prime_tower_infill_gap` default (`PrintConfig.cpp`), in percent.
const DEFAULT_PRIME_TOWER_INFILL_GAP: f32 = 150.0;

/// Canonical `filament_tower_interface_pre_extrusion_dist` default
/// (`PrintConfig.cpp`), in mm.
const DEFAULT_TOWER_INTERFACE_PRE_EXTRUSION_DIST: f32 = 10.0;

/// Canonical `filament_tower_interface_pre_extrusion_length` default
/// (`PrintConfig.cpp`), in mm.
const DEFAULT_TOWER_INTERFACE_PRE_EXTRUSION_LENGTH: f32 = 0.0;

/// Canonical `filament_tower_interface_purge_volume` default
/// (`PrintConfig.cpp`), in mm^3.
const DEFAULT_TOWER_INTERFACE_PURGE_VOLUME: f32 = 20.0;

/// Canonical `filament_tower_ironing_area` default (`PrintConfig.cpp`), in mm^2.
const DEFAULT_TOWER_IRONING_AREA: f32 = 4.0;

/// Wipe tower purge/prime path generator.
///
/// Generates rectangular rectilinear scan-line purge extrusions at each
/// tool change location across all layers plus the canonical finish-layer body
/// (inner perimeter, grid infill, outer wall, first-layer brim).
pub struct WipeTower {
    tower_x: f32,
    tower_y: f32,
    tower_width: f32,
    purge_volume: f32,
    line_width: f32,
    enabled: bool,
    retract_length: f32,
    printable_area: Vec<(f32, f32)>,
    /// Per-filament-pair purge volumes in mm^3, indexed `[from_tool][to_tool]`.
    /// Empty when the profile supplied no `flush_volumes_matrix`, in which case
    /// every tool change falls back to the flat `purge_volume` (or the
    /// incoming tool's `filament_prime_volume` override).
    flush_volumes: Vec<Vec<f32>>,
    /// Scale applied to every `flush_volumes` entry. Inert while `flush_volumes`
    /// is empty — it never scales the `purge_volume` fallback.
    flush_multiplier: f32,
    /// Length of filament (mm) the extruder extrudes for detection during a
    /// filament change; the purge volume for that change is reduced by the
    /// corresponding volume (canonical `grab_length`).
    grab_length: f32,
    /// Per-tool floor on the tower purge (`filament_minimal_purge_on_wipe_tower`,
    /// ADR-0075 `vector_scope = "tool"`).
    minimal_purge: BTreeMap<u32, f32>,
    /// Root-level scalar fallback for `filament_minimal_purge_on_wipe_tower`.
    minimal_purge_fallback: f32,
    /// `single_extruder_multi_material` (canonical default true).
    single_extruder_multi_material: bool,
    /// Per-tool ramming parameters parsed once at construction.
    ramming_params: BTreeMap<u32, ToolRamming>,
    /// Fallback ramming parameters for tools with no resolved entry.
    default_ramming: ToolRamming,
    /// Parsed per-extruder `extruder_printable_area` polygons.
    extruder_printable_areas: BTreeMap<u32, Vec<(f32, f32)>>,
    /// Parsed per-extruder `extruder_printable_height` values (mm).
    extruder_printable_height: BTreeMap<u32, f32>,
    /// Root-level scalar fallback for `extruder_printable_height`.
    extruder_printable_height_fallback: f32,
    /// Belt-printer floor plane in the slicing frame (`None` in Cartesian mode).
    belt_floor: Option<slicer_sdk::belt_floor::BeltFloor>,
    /// Absorb tool-change purge volume into sparse/internal infill of `to_tool`.
    flush_into_infill: bool,
    /// Absorb tool-change purge volume into support extrusions of `to_tool`.
    flush_into_support: bool,
    /// Absorb tool-change purge volume into object extrusions of `to_tool`.
    flush_into_objects: bool,
    /// When true on a belt printer, the synthetic belt purge prism replaces the
    /// classic rectangular wipe tower.
    belt_purge_tower_enabled: bool,
    /// `prime_tower_infill_gap` percent (canonical default 150).
    infill_gap_percent: f32,
    /// `wipe_tower_bridging` mm (canonical default 10.0).
    bridging: f32,
    /// `wipe_tower_no_sparse_layers` (canonical default false).
    no_sparse_layers: bool,
    /// `prime_tower_skip_points` (canonical default true).
    skip_points: bool,
    /// 1-based forced body filament, 0 = auto.
    wipe_tower_filament: i64,
    /// Whether `timelapse_type` selects canonical smooth mode.
    timelapse_smooth: bool,
    /// `prime_tower_brim_width` mm; negative selects the auto height formula.
    brim_width: f32,
    /// `prime_tower_enable_framework`: force every layer to the first layer's depth.
    enable_framework: bool,
    /// Optional host `layer_height` override (mm); absent keeps the Δz derivation.
    layer_height_override: Option<f32>,
    /// Parsed `bed_exclude_area` polygon; empty when absent or degenerate.
    bed_exclude_area: Vec<(f32, f32)>,
    /// Per-incoming-tool `filament_prime_volume` overrides (mm^3).
    filament_prime_volume: BTreeMap<u32, f32>,
    /// `enable_tower_interface_features` (canonical default false): gates the
    /// interface purge volume, pre-extrusion travel/lead-in, and flat ironing.
    interface_features: bool,
    /// `enable_filament_ramming` (canonical default true): prepends a ramming
    /// zigzag to each purge block.
    ramming: bool,
    /// `prime_tower_flat_ironing` (canonical default false): appends a trailing
    /// ironing pass when `interface_features` is also on.
    flat_ironing: bool,
    /// Per-incoming-tool `filament_tower_interface_pre_extrusion_dist` (mm).
    tower_interface_pre_extrusion_dist: BTreeMap<u32, f32>,
    /// Per-incoming-tool `filament_tower_interface_pre_extrusion_length` (mm).
    tower_interface_pre_extrusion_length: BTreeMap<u32, f32>,
    /// Per-incoming-tool `filament_tower_interface_purge_volume` (mm^3).
    tower_interface_purge_volume: BTreeMap<u32, f32>,
    /// Per-incoming-tool `filament_tower_ironing_area` (mm^2).
    tower_ironing_area: BTreeMap<u32, f32>,
    /// `wipe_tower_wall_type` (canonical default `rib`).
    wall_type: WallType,
    /// `wipe_tower_cone_angle` degrees (canonical default 30.0).
    cone_angle: f32,
    /// `wipe_tower_rib_width` mm (canonical default 8.0).
    rib_width: f32,
    /// `wipe_tower_extra_rib_length` mm (canonical default 0.0).
    extra_rib_length: f32,
    /// `wipe_tower_fillet_wall` (canonical default true; rib branch only).
    fillet_wall: bool,
    /// `wipe_tower_rotation_angle` degrees (canonical default 0.0).
    rotation_angle: f32,
    /// `wipe_tower_extra_flow` percent (canonical default 100.0).
    extra_flow_percent: f32,
    /// `prime_volume_mode` (canonical default `Default`).
    prime_volume_mode: PrimeVolumeMode,
    /// Per-extruder `flush_multiplier_fast` values (canonical default 1.2).
    flush_multiplier_fast: Vec<f32>,
}

/// Canonical `prime_volume_mode` enum (`PrintConfig.hpp::PrimeVolumeMode`,
/// `s_keys_map_PrimeVolumeMode` in `PrintConfig.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrimeVolumeMode {
    /// Default purge volumes.
    Default,
    /// Cap the prime-volume fallback at `SAVING_PRIME_VOLUME_MM3`.
    Saving,
    /// Scale matrix entries by `flush_multiplier_fast`.
    Fast,
}

/// Canonical `flush_multiplier_fast` default (`PrintConfig.cpp`).
const DEFAULT_FLUSH_MULTIPLIER_FAST: f32 = 1.2;

/// Canonical `Saving` mode prime-volume cap (`Print.cpp::Print::_make_wipe_tower`
/// `wipe_volume_ec` / `wipe_volume_nc = 15.f`, and
/// `GCode/WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`), in mm^3.
const SAVING_PRIME_VOLUME_MM3: f32 = 15.0;

/// Planned tower depths for one print.
#[derive(Debug, Clone, PartialEq)]
pub struct TowerPlan {
    /// Planned depth (mm) of the tower body on each input layer, in layer order.
    pub layer_depths: Vec<f32>,
    /// Tower-wide maximum depth (mm): max layer depth + line width.
    pub max_depth: f32,
    /// Whether the tower body is emitted on each input layer.
    pub emit_body: Vec<bool>,
    /// Indices of layers that emit body geometry.
    pub body_layers: Vec<usize>,
    /// Per-layer purge-block depths, in ascending `after_entity_index` order
    /// (the tiling order).
    pub tool_change_depths: Vec<Vec<f32>>,
    /// Layer height (mm) used for each input layer.
    pub layer_heights: Vec<f32>,
    /// Whether canonical smooth timelapse mode produced the plan.
    pub smooth: bool,
}

/// Canonical OrcaSlicer default for `filament_minimal_purge_on_wipe_tower`
/// (`PrintConfig.cpp`), in mm^3.
const DEFAULT_MINIMAL_PURGE: f32 = 15.0;

/// Canonical `filament_ramming_parameters` default (`PrintConfig.cpp`).
const DEFAULT_RAMMING_PARAMETERS: &str = "120 100 6.6 6.8 7.2 7.6 7.9 8.2 8.7 9.4 9.9 10.0|\
 0.05 6.6 0.45 6.8 0.95 7.8 1.45 8.3 1.95 9.7 2.45 10 2.95 7.6 3.45 7.6 3.95 7.6 4.45 7.6 \
 4.95 7.6";

/// Parsed per-tool ramming parameters (canonical `WipeTower2::FilamentParameters`).
#[derive(Debug, Clone)]
struct ToolRamming {
    line_width_multiplicator: f32,
    step_multiplicator: f32,
    speed: Vec<f32>,
    multitool_ramming: bool,
    multitool_time: f32,
}

impl Default for ToolRamming {
    fn default() -> Self {
        let (line_width_multiplicator, step_multiplicator, speed) =
            parse_ramming_parameters(DEFAULT_RAMMING_PARAMETERS);
        Self {
            line_width_multiplicator,
            step_multiplicator,
            speed,
            multitool_ramming: false,
            multitool_time: 0.0,
        }
    }
}

impl ToolRamming {
    /// Canonical `WipeTower2::set_extruder` ramming-parameter resolution.
    fn from_config(config: &ConfigView, tool: u32, semm: bool) -> Self {
        if semm {
            let raw = tool_string_value(config, tool, "filament_ramming_parameters")
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_RAMMING_PARAMETERS.to_string());
            let (line_width_multiplicator, step_multiplicator, speed) =
                parse_ramming_parameters(&raw);
            Self {
                line_width_multiplicator,
                step_multiplicator,
                speed,
                multitool_ramming: false,
                multitool_time: 0.0,
            }
        } else {
            let enabled =
                tool_bool_value(config, tool, "filament_multitool_ramming").unwrap_or(false);
            let vol =
                tool_f32_value(config, tool, "filament_multitool_ramming_volume").unwrap_or(10.0);
            let flow =
                tool_f32_value(config, tool, "filament_multitool_ramming_flow").unwrap_or(10.0);
            Self {
                line_width_multiplicator: 2.0,
                step_multiplicator: 1.0,
                speed: vec![flow],
                multitool_ramming: enabled && vol > 0.0 && flow > 0.0,
                multitool_time: if flow > 0.0 { vol / flow } else { 0.0 },
            }
        }
    }
}

/// Parse the prefix before `|` of `filament_ramming_parameters`: two
/// space-delimited multiplicators (stored as percent) followed by ramming
/// speeds (`WipeTower2::set_extruder`).
fn parse_ramming_parameters(raw: &str) -> (f32, f32, Vec<f32>) {
    let prefix = raw.split('|').next().unwrap_or("");
    let mut tokens = prefix.split_whitespace();
    let line_width = tokens
        .next()
        .and_then(|token| token.parse::<f32>().ok())
        .unwrap_or(120.0)
        / 100.0;
    let step = tokens
        .next()
        .and_then(|token| token.parse::<f32>().ok())
        .unwrap_or(100.0)
        / 100.0;
    let speeds = tokens
        .filter_map(|token| token.parse::<f32>().ok())
        .collect();
    (line_width, step, speeds)
}

/// Per-tool float read: child view first, then root scalar or root vector
/// indexed by `tool` with first-element fallback (`ConfigOptionVector::get_at`).
fn tool_f32_value(config: &ConfigView, tool: u32, key: &str) -> Option<f32> {
    if let Some(child) = config.for_tool(tool) {
        if let Some(value) = child.get_float(key) {
            return Some(value as f32);
        }
    }
    match config.get(key)? {
        ConfigValue::List(items) => items
            .get(tool as usize)
            .or_else(|| items.first())
            .and_then(config_value_f32),
        other => config_value_f32(other),
    }
}

/// Per-tool bool read through the same child/root fallback as [`tool_f32_value`].
fn tool_bool_value(config: &ConfigView, tool: u32, key: &str) -> Option<bool> {
    if let Some(child) = config.for_tool(tool) {
        if let Some(value) = child.get_bool(key) {
            return Some(value);
        }
    }
    match config.get(key)? {
        ConfigValue::Bool(value) => Some(*value),
        ConfigValue::List(items) => {
            items
                .get(tool as usize)
                .or_else(|| items.first())
                .and_then(|item| match item {
                    ConfigValue::Bool(value) => Some(*value),
                    _ => None,
                })
        }
        _ => None,
    }
}

/// Per-tool string read through the same child/root fallback.
fn tool_string_value(config: &ConfigView, tool: u32, key: &str) -> Option<String> {
    if let Some(child) = config.for_tool(tool) {
        if let Some(value) = child.get_string(key) {
            return Some(value.to_string());
        }
    }
    match config.get(key)? {
        ConfigValue::String(value) => Some(value.clone()),
        ConfigValue::List(items) => {
            items
                .get(tool as usize)
                .or_else(|| items.first())
                .and_then(|item| match item {
                    ConfigValue::String(value) => Some(value.clone()),
                    _ => None,
                })
        }
        _ => None,
    }
}

/// Parse a comma-delimited `ConfigOptionPointsGroups` group
/// (`"x0xy0,x1xy1,..."`) into `(x, y)` vertices.
fn parse_points_group(raw: &str) -> Vec<(f32, f32)> {
    raw.split(',')
        .filter_map(|point| {
            slicer_ir::parse_orca_point_string(point.trim()).map(|(x, y)| (x as f32, y as f32))
        })
        .collect()
}

/// Parse one `ConfigValue` holding an `extruder_printable_area` record: a
/// group string, a list of point strings, or interleaved floats.
fn parse_points_value(value: &ConfigValue) -> Vec<(f32, f32)> {
    match value {
        ConfigValue::String(text) => parse_points_group(text),
        ConfigValue::List(items) => {
            if items
                .iter()
                .all(|item| matches!(item, ConfigValue::String(_)))
            {
                let mut points = Vec::new();
                for item in items {
                    if let ConfigValue::String(text) = item {
                        if let Some((x, y)) = slicer_ir::parse_orca_point_string(text.trim()) {
                            points.push((x as f32, y as f32));
                        }
                    }
                }
                points
            } else {
                let floats: Vec<f32> = items.iter().filter_map(config_value_f32).collect();
                if floats.len() >= 6 && floats.len().is_multiple_of(2) {
                    floats.chunks(2).map(|pair| (pair[0], pair[1])).collect()
                } else {
                    Vec::new()
                }
            }
        }
        _ => Vec::new(),
    }
}

/// Canonical OrcaSlicer default for `flush_multiplier` (`PrintConfig.cpp`).
const DEFAULT_FLUSH_MULTIPLIER: f32 = 0.3;

/// Cross-section (mm^2) of the grab-length filament, `(diameter/2)^2 * PI`
/// for canonical's 1.75 mm filament — the `2.4` constant both canonical read
/// sites hardcode (`GCode.cpp` toolchange path, `Print.cpp` wipe-tower
/// planning, each with the comment `//(diameter/2)^2*PI=2.4`). Kept as the
/// same constant for exact parity; the port's `filament_diameter` is
/// per-filament (Tier D fog) and canonical itself does not use it here.
const GRAB_CROSS_SECTION: f32 = 2.4;

/// Parse a flat, row-major `N*N` float list into `[from_tool][to_tool]` rows.
///
/// Mirrors canonical `WipeTower2::extract_wipe_volumes`, which derives the
/// extruder count as `sqrt(size)` and slices the flat vector into rows. Unlike
/// canonical this rejects a non-square length instead of truncating it: a
/// mis-sized matrix silently mis-indexes every pair, which is worse than a
/// startup error.
fn parse_flush_volumes_matrix(raw: &[f64]) -> Result<Vec<Vec<f32>>, ModuleError> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let n = (raw.len() as f64).sqrt().round() as usize;
    if n == 0 || n * n != raw.len() {
        return Err(ModuleError::fatal(
            5,
            format!(
                "flush_volumes_matrix has {} entries; expected a perfect square (N*N for N tools)",
                raw.len()
            ),
        ));
    }
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        rows.push(raw[i * n..(i + 1) * n].iter().map(|v| *v as f32).collect());
    }
    Ok(rows)
}

/// Parse a flat `[x0, y0, x1, y1, …]` float list into `(x, y)` vertex pairs.
///
/// Returns `Err` if the list is empty, has odd length, or has fewer than 6
/// values (i.e. fewer than 3 vertices — not a polygon).
/// Read a config key as a flat `f64` list, accepting both spellings of a bed
/// polygon.
///
/// This port models `printable_area` as interleaved `[x0, y0, x1, y1, ...]`
/// numbers, but an Orca 3MF plate serialises the same key as point strings
/// (`["0x0", "250x0", "250x210", "0x210"]`), which expand to two entries each
/// via `slicer_ir::parse_orca_point_string`. Entries in neither form are
/// skipped, exactly as before — `parse_printable_area` is what judges whether
/// what survived is a usable polygon.
fn float_list_from_config(config: &ConfigView, key: &str) -> Option<Vec<f64>> {
    let Some(ConfigValue::List(items)) = config.get(key) else {
        return None;
    };
    let mut raw: Vec<f64> = Vec::with_capacity(items.len() * 2);
    for v in items {
        match v {
            ConfigValue::Float(f) => raw.push(*f),
            ConfigValue::Int(i) => raw.push(*i as f64),
            ConfigValue::String(s) => {
                if let Some((x, y)) = slicer_ir::parse_orca_point_string(s) {
                    raw.push(x);
                    raw.push(y);
                }
            }
            _ => {}
        }
    }
    Some(raw)
}

fn parse_printable_area(raw: &[f64]) -> Result<Vec<(f32, f32)>, ModuleError> {
    if raw.is_empty() {
        return Err(ModuleError::fatal(
            2,
            "printable_area config is empty; expected at least 6 values [x0,y0,x1,y1,x2,y2]",
        ));
    }
    if !raw.len().is_multiple_of(2) {
        return Err(ModuleError::fatal(
            2,
            format!(
                "printable_area has odd length {}; must be even (interleaved x,y pairs)",
                raw.len()
            ),
        ));
    }
    if raw.len() < 6 {
        return Err(ModuleError::fatal(
            2,
            format!(
                "printable_area has only {} values; need at least 6 for a 3-vertex polygon",
                raw.len()
            ),
        ));
    }
    Ok(raw.chunks(2).map(|c| (c[0] as f32, c[1] as f32)).collect())
}

/// Closed wipe-tower wall shape selected by `wipe_tower_wall_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WallType {
    Rectangle,
    Cone,
    Rib,
}

/// Canonical `wipe_tower_cone_angle` default (`PrintConfig.cpp`), in degrees.
const DEFAULT_CONE_ANGLE: f32 = 30.0;

/// Canonical `wipe_tower_rib_width` default (`PrintConfig.cpp`), in mm.
const DEFAULT_RIB_WIDTH: f32 = 8.0;

/// Canonical `wipe_tower_extra_rib_length` default (`PrintConfig.cpp`), in mm.
const DEFAULT_EXTRA_RIB_LENGTH: f32 = 0.0;

/// Canonical `wipe_tower_extra_flow` default (`PrintConfig.cpp`), in percent.
const DEFAULT_EXTRA_FLOW_PERCENT: f32 = 100.0;

/// Parse `prime_volume_mode` (`Default` / `Saving` / `Fast`, default `Default`).
///
/// Any unknown string or wrong-typed value is a fatal config error naming the
/// key, matching `manifest.rs`'s enum validation.
fn parse_prime_volume_mode(config: &ConfigView) -> Result<PrimeVolumeMode, ModuleError> {
    match config.get("prime_volume_mode") {
        None => Ok(PrimeVolumeMode::Default),
        Some(ConfigValue::String(text)) => match text.as_str() {
            "Default" => Ok(PrimeVolumeMode::Default),
            "Saving" => Ok(PrimeVolumeMode::Saving),
            "Fast" => Ok(PrimeVolumeMode::Fast),
            other => Err(ModuleError::fatal(
                6,
                format!(
                    "prime_volume_mode = {other:?} is invalid; expected \"Default\", \"Saving\", or \"Fast\""
                ),
            )),
        },
        Some(other) => Err(ModuleError::fatal(
            6,
            format!(
                "prime_volume_mode has unsupported value {other:?}; expected \"Default\", \"Saving\", or \"Fast\""
            ),
        )),
    }
}

/// Parse `wipe_tower_wall_type` (`rectangle` / `cone` / `rib`, default `rib`).
fn parse_wall_type(config: &ConfigView) -> Result<WallType, ModuleError> {
    match config.get("wipe_tower_wall_type") {
        None => Ok(WallType::Rib),
        Some(ConfigValue::String(text)) => match text.as_str() {
            "rectangle" => Ok(WallType::Rectangle),
            "cone" => Ok(WallType::Cone),
            "rib" => Ok(WallType::Rib),
            other => Err(ModuleError::fatal(
                6,
                format!(
                    "wipe_tower_wall_type = {other:?} is invalid; expected \"rectangle\", \"cone\", or \"rib\""
                ),
            )),
        },
        Some(other) => Err(ModuleError::fatal(
            6,
            format!(
                "wipe_tower_wall_type has unsupported value {other:?}; expected \"rectangle\", \"cone\", or \"rib\""
            ),
        )),
    }
}

/// Signed area of an open polygon ring (positive when counter-clockwise).
fn signed_area(ring: &[(f32, f32)]) -> f32 {
    let n = ring.len();
    if n < 3 {
        return 0.0;
    }
    let mut area = 0.0_f32;
    for i in 0..n {
        let (x0, y0) = ring[i];
        let (x1, y1) = ring[(i + 1) % n];
        area += x0 * y1 - x1 * y0;
    }
    0.5 * area
}

fn ensure_ccw(mut ring: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

/// Strictly-inside test: boundary points return `false` so a vertex lying on
/// another polygon's edge stays a union-boundary candidate.
fn point_strictly_inside(px: f32, py: f32, polygon: &[(f32, f32)]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        let cross = (xj - xi) * (py - yi) - (yj - yi) * (px - xi);
        let dot = (px - xi) * (xj - xi) + (py - yi) * (yj - yi);
        let len2 = (xj - xi) * (xj - xi) + (yj - yi) * (yj - yi);
        if cross.abs() < 1e-4 && dot >= 0.0 && dot <= len2 {
            return false;
        }
        j = i;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        if (yi > py) != (yj > py) {
            let x_at_y = (xj - xi) * (py - yi) / (yj - yi) + xi;
            if px < x_at_y {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn segment_intersection(
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    p4: (f32, f32),
) -> Option<(f32, f32)> {
    let d1 = (p2.0 - p1.0, p2.1 - p1.1);
    let d2 = (p4.0 - p3.0, p4.1 - p3.1);
    let denom = d1.0 * d2.1 - d1.1 * d2.0;
    if denom.abs() < 1e-8 {
        return None;
    }
    let diff = (p3.0 - p1.0, p3.1 - p1.1);
    let t = (diff.0 * d2.1 - diff.1 * d2.0) / denom;
    let u = (diff.0 * d1.1 - diff.1 * d1.0) / denom;
    if (-1e-5..=1.0 + 1e-5).contains(&t) && (-1e-5..=1.0 + 1e-5).contains(&u) {
        Some((p1.0 + t * d1.0, p1.1 + t * d1.1))
    } else {
        None
    }
}

/// Analytic polygon union for polygons sharing a common interior point
/// (star-shaped union): collect exposed vertices and edge intersections, then
/// order them angularly around the common centre. Avoids a boolean crate.
fn union_polygons(polygons: &[Vec<(f32, f32)>]) -> Vec<(f32, f32)> {
    let polygons: Vec<Vec<(f32, f32)>> = polygons
        .iter()
        .filter(|polygon| polygon.len() >= 3)
        .map(|polygon| ensure_ccw(polygon.clone()))
        .collect();
    if polygons.is_empty() {
        return Vec::new();
    }
    if polygons.len() == 1 {
        return polygons[0].clone();
    }
    let mut candidates: Vec<(f32, f32)> = Vec::new();
    let mut push_candidate = |point: (f32, f32)| {
        if !candidates.iter().any(|existing: &(f32, f32)| {
            (existing.0 - point.0).abs() < 1e-4 && (existing.1 - point.1).abs() < 1e-4
        }) {
            candidates.push(point);
        }
    };
    for (i, polygon) in polygons.iter().enumerate() {
        for &vertex in polygon {
            let covered = polygons
                .iter()
                .enumerate()
                .any(|(j, other)| j != i && point_strictly_inside(vertex.0, vertex.1, other));
            if !covered {
                push_candidate(vertex);
            }
        }
    }
    for (i, first) in polygons.iter().enumerate() {
        for second in polygons.iter().skip(i + 1) {
            for a in 0..first.len() {
                let a0 = first[a];
                let a1 = first[(a + 1) % first.len()];
                for b in 0..second.len() {
                    let b0 = second[b];
                    let b1 = second[(b + 1) % second.len()];
                    if let Some(point) = segment_intersection(a0, a1, b0, b1) {
                        push_candidate(point);
                    }
                }
            }
        }
    }
    if candidates.len() < 3 {
        return polygons[0].clone();
    }
    let center = (
        candidates.iter().map(|point| point.0).sum::<f32>() / candidates.len() as f32,
        candidates.iter().map(|point| point.1).sum::<f32>() / candidates.len() as f32,
    );
    candidates.sort_by(|a, b| {
        let angle_a = (a.1 - center.1).atan2(a.0 - center.0);
        let angle_b = (b.1 - center.1).atan2(b.0 - center.0);
        angle_a
            .partial_cmp(&angle_b)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // Drop consecutive near-duplicates left by the angular sort.
    let mut ring: Vec<(f32, f32)> = Vec::with_capacity(candidates.len());
    for point in candidates {
        if ring
            .last()
            .is_none_or(|last| (last.0 - point.0).abs() >= 1e-4 || (last.1 - point.1).abs() >= 1e-4)
        {
            ring.push(point);
        }
    }
    if ring.len() > 2 {
        let first = ring[0];
        let last = *ring.last().expect("ring non-empty");
        if (first.0 - last.0).abs() < 1e-4 && (first.1 - last.1).abs() < 1e-4 {
            ring.pop();
        }
    }
    ring
}

/// Rectangular bar of half-width `half` along `p1 → p2`, extended by
/// `extend` past both ends (`WipeTower2::generate_rib_polygon`'s
/// `generate_rectange` + `Line::extend`).
fn rib_bar(p1: (f32, f32), p2: (f32, f32), half: f32, extend: f32) -> Vec<(f32, f32)> {
    let dx = p2.0 - p1.0;
    let dy = p2.1 - p1.1;
    let length = (dx * dx + dy * dy).sqrt();
    if length <= 0.0 || half <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / length, dy / length);
    let start = (p1.0 - ux * extend, p1.1 - uy * extend);
    let end = (p2.0 + ux * extend, p2.1 + uy * extend);
    let (nx, ny) = (-uy * half, ux * half);
    vec![
        (start.0 + nx, start.1 + ny),
        (start.0 - nx, start.1 - ny),
        (end.0 - nx, end.1 - ny),
        (end.0 + nx, end.1 + ny),
    ]
}

/// Canonical `rounding_polygon` (`WipeTower2.cpp`): replace every junction
/// whose `abs(cosangle) < cos(angle_tol)` with a 20-point tangent arc of radius
/// `min(rounding, ab_len / 2.1, bc_len / 2.1)`.
fn round_corners(polygon: &[(f32, f32)], rounding: f32, angle_tol_rad: f32) -> Vec<(f32, f32)> {
    const ARC_FIT_SIZE: usize = 20;
    if polygon.len() < 3 {
        return polygon.to_vec();
    }
    let cos_angle_tol = angle_tol_rad.cos().abs();
    let count = polygon.len();
    let mut result: Vec<(f32, f32)> = Vec::with_capacity(count * 2);
    for i in 0..count {
        let a = polygon[(i + count - 1) % count];
        let b = polygon[i];
        let c = polygon[(i + 1) % count];
        let ab_len = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        let bc_len = ((b.0 - c.0).powi(2) + (b.1 - c.1).powi(2)).sqrt();
        if ab_len <= 1e-6 || bc_len <= 1e-6 {
            result.push(b);
            continue;
        }
        let ab = ((b.0 - a.0) / ab_len, (b.1 - a.1) / ab_len);
        let bc = ((c.0 - b.0) / bc_len, (c.1 - b.1) / bc_len);
        let cosangle = (ab.0 * bc.0 + ab.1 * bc.1).clamp(-1.0, 1.0);
        if cosangle.abs() < cos_angle_tol {
            let real_rounding_dis = rounding.min(ab_len / 2.1).min(bc_len / 2.1);
            let left = (
                b.0 - ab.0 * real_rounding_dis,
                b.1 - ab.1 * real_rounding_dis,
            );
            let right = (
                b.0 + bc.0 * real_rounding_dis,
                b.1 + bc.1 * real_rounding_dis,
            );
            let is_ccw = ab.0 * bc.1 - ab.1 * bc.0 > 0.0;
            let half_angle = cosangle.acos() / 2.0;
            let sin_half = half_angle.sin();
            let diff = (right.0 - left.0, right.1 - left.1);
            let diff_len = (diff.0 * diff.0 + diff.1 * diff.1).sqrt();
            if sin_half.abs() <= 1e-6 || diff_len <= 1e-6 {
                result.push(b);
                continue;
            }
            let mut dir = (-diff.1 / diff_len, diff.0 / diff_len);
            if !is_ccw {
                dir = (-dir.0, -dir.1);
            }
            let distance = real_rounding_dis / sin_half;
            let center = (b.0 + dir.0 * distance, b.1 + dir.1 * distance);
            let radius = ((left.0 - center.0).powi(2) + (left.1 - center.1).powi(2)).sqrt();
            let start = (left.1 - center.1).atan2(left.0 - center.0);
            let end = (right.1 - center.1).atan2(right.0 - center.0);
            let mut delta = end - start;
            if is_ccw {
                while delta <= 0.0 {
                    delta += 2.0 * std::f32::consts::PI;
                }
            } else {
                while delta >= 0.0 {
                    delta -= 2.0 * std::f32::consts::PI;
                }
            }
            for j in 0..ARC_FIT_SIZE {
                let angle = start + (j as f32 / ARC_FIT_SIZE as f32) * delta;
                result.push((
                    center.0 + radius * angle.cos(),
                    center.1 + radius * angle.sin(),
                ));
            }
            result.push(right);
        } else {
            result.push(b);
        }
    }
    let mut deduped: Vec<(f32, f32)> = Vec::with_capacity(result.len());
    for point in result {
        if deduped
            .last()
            .is_none_or(|last| (last.0 - point.0).abs() >= 1e-5 || (last.1 - point.1).abs() >= 1e-5)
        {
            deduped.push(point);
        }
    }
    if deduped.len() > 2 {
        let first = deduped[0];
        let last = *deduped.last().expect("deduped non-empty");
        if (first.0 - last.0).abs() < 1e-5 && (first.1 - last.1).abs() < 1e-5 {
            deduped.pop();
        }
    }
    deduped
}

/// Read a numeric scalar from a `ConfigValue` (plain or percent spelling).
fn config_value_f32(value: &ConfigValue) -> Option<f32> {
    match value {
        ConfigValue::Float(v) => Some(*v as f32),
        ConfigValue::Int(i) => Some(*i as f32),
        ConfigValue::Percent(p) => Some(*p as f32),
        ConfigValue::FloatOrPercent { value, .. } => Some(*value as f32),
        ConfigValue::String(text) => text
            .trim()
            .strip_suffix('%')
            .unwrap_or(text.trim())
            .parse::<f64>()
            .ok()
            .map(|v| v as f32),
        _ => None,
    }
}

/// Read a `percent`-typed config key's raw magnitude, falling back to `default`.
fn read_percent(config: &ConfigView, key: &str, default: f32) -> f32 {
    config
        .get(key)
        .and_then(config_value_f32)
        .unwrap_or(default)
}

/// Collect a tool-scoped float vector from either a `List` value on the root
/// view or per-tool child views (`config.for_tool(tool)`).
fn read_tool_float_map(config: &ConfigView, key: &str) -> BTreeMap<u32, f32> {
    let mut map = BTreeMap::new();
    if let Some(ConfigValue::List(items)) = config.get(key) {
        for (index, item) in items.iter().enumerate() {
            if let Some(value) = config_value_f32(item) {
                map.insert(index as u32, value);
            }
        }
    }
    for tool in config.tool_view_indices() {
        if let Some(child) = config.for_tool(tool) {
            if let Some(value) = child.get(key).and_then(config_value_f32) {
                map.insert(tool, value);
            }
        }
    }
    if map.is_empty() {
        if let Some(value) = config.get(key).and_then(config_value_f32) {
            map.insert(0, value);
        }
    }
    map
}

/// Parse `timelapse_type` accepting both the port's word vocabulary and
/// canonical OrcaSlicer `s_keys_map_TimelapseType`'s `"0"` / `"1"` ingest
/// spellings; any other value is a fatal config error naming the key.
fn parse_timelapse_smooth(config: &ConfigView) -> Result<bool, ModuleError> {
    match config.get("timelapse_type") {
        None => Ok(false),
        Some(ConfigValue::String(text)) => match text.as_str() {
            "traditional" | "0" => Ok(false),
            "smooth" | "1" => Ok(true),
            other => Err(ModuleError::fatal(
                6,
                format!(
                    "timelapse_type = {other:?} is invalid; expected \"traditional\" (\"0\") or \"smooth\" (\"1\")"
                ),
            )),
        },
        Some(other) => Err(ModuleError::fatal(
            6,
            format!(
                "timelapse_type has unsupported value {other:?}; expected \"traditional\" (\"0\") or \"smooth\" (\"1\")"
            ),
        )),
    }
}

/// Point-in-polygon test using ray casting (even-odd rule).
///
/// Returns `true` if `(px, py)` is strictly inside or on the boundary of the polygon.
fn point_in_polygon(px: f32, py: f32, polygon: &[(f32, f32)]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        // On-edge: if the point lies on the segment, treat as inside.
        let on_edge = {
            let cross = (xj - xi) * (py - yi) - (yj - yi) * (px - xi);
            let dot = (px - xi) * (xj - xi) + (py - yi) * (yj - yi);
            let len2 = (xj - xi) * (xj - xi) + (yj - yi) * (yj - yi);
            cross.abs() < 1e-4 && dot >= 0.0 && dot <= len2
        };
        if on_edge {
            return true;
        }
        j = i;
    }
    let points: Vec<[f32; 2]> = polygon.iter().map(|&(x, y)| [x, y]).collect();
    slicer_ir::polygon_predicate::point_in_ring_f32(&points, px, py)
}

impl WipeTower {
    /// Construct from a config view, reading wipe tower settings.
    ///
    /// Required reads (packet 06 fail-closed semantics; mirrors
    /// arachne-perimeters): the registry seeds every declared key's default
    /// into a bound view, so an absent key is a contract violation, not a
    /// configurable fallback. `wipe_tower_enabled` is additionally a typed
    /// host `ResolvedConfig` field, whose own default travels through
    /// `to_config_map` (`false`, matching the pre-migration literal).
    ///
    /// `printable_area` is parsed here exactly once — at construction — and the
    /// resulting polygon is consumed once per whole print by `run_finalization`,
    /// which never re-reads the key; see the `printable_area` `denied_scopes`
    /// comment in `modules/core-modules/wipe-tower/wipe-tower.toml` (ADR-0069
    /// states the per-key rule; the comment applies it to this key).
    pub fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required read (config-scope-resolution plan): declared in the
        // manifest, so a bound view always holds it.
        let enabled = config.require_bool("enable_prime_tower")?;

        let tower_x = config.require_float("wipe_tower_x")? as f32;

        let tower_y = config.require_float("wipe_tower_y")? as f32;

        // Required reads: both keys are declared in the manifest, so a bound
        // view always holds their registry defaults (width 60.0, purge 45.0 —
        // ticket 100 aligned `prime_volume` to OrcaSlicer's default).
        let tower_width = config.require_float("prime_tower_width")? as f32;

        let purge_volume = config.require_float("prime_volume")? as f32;

        let line_width = config.require_float("line_width")? as f32;

        let retract_length = config.require_float("retract_length")? as f32;

        // Parse printable_area from config (interleaved [x0,y0,x1,y1,...] or
        // Orca point strings — see `float_list_from_config`). The polygon parse
        // is the only judge of usability: a present-but-unusable list (empty,
        // odd length, fewer than three vertices) and an absent key both fall
        // back to the module's declared 250×250 mm default bed. The bed polygon
        // is parsed here, at construction, and consumed once per whole print —
        // the `printable_area` `denied_scopes` comment in
        // `modules/core-modules/wipe-tower/wipe-tower.toml` applies ADR-0069's
        // per-key deny-list rule to this key.
        let default_bed = || vec![(0.0, 0.0), (250.0, 0.0), (250.0, 250.0), (0.0, 250.0)];
        let printable_area = match float_list_from_config(config, "printable_area") {
            Some(raw) => parse_printable_area(&raw).unwrap_or_else(|_| default_bed()),
            None => default_bed(),
        };

        // `flush_volumes_matrix` / `flush_multiplier`: the manifest default of a
        // plain float or float-list key never reaches a module (only `percent` /
        // `float_or_percent` schema defaults are threaded into `ResolvedConfig`
        // by `resolve_global_config`), so the effective defaults live here.
        let flush_volumes = match float_list_from_config(config, "flush_volumes_matrix") {
            Some(raw) => parse_flush_volumes_matrix(&raw)?,
            None => Vec::new(),
        };

        let flush_multiplier = match config.get("flush_multiplier") {
            Some(ConfigValue::Float(v)) => *v as f32,
            _ => DEFAULT_FLUSH_MULTIPLIER,
        };

        // `grab_length`: canonical default 0 (inert). The manifest default of a
        // plain float never reaches a module (only `percent` / `float_or_percent`
        // schema defaults are threaded into `ResolvedConfig`), so the effective
        // default lives here, matching the manifest row.
        let grab_length = match config.get("grab_length") {
            Some(ConfigValue::Float(v)) => *v as f32,
            _ => 0.0,
        };

        let single_extruder_multi_material = config
            .get_bool("single_extruder_multi_material")
            .unwrap_or(true);
        let minimal_purge_fallback = config
            .get_float("filament_minimal_purge_on_wipe_tower")
            .map(|v| v as f32)
            .unwrap_or(DEFAULT_MINIMAL_PURGE);
        let mut tool_indices: BTreeSet<u32> = config.tool_view_indices().collect();
        tool_indices.insert(0);
        for key in [
            "filament_minimal_purge_on_wipe_tower",
            "filament_ramming_parameters",
            "filament_multitool_ramming",
            "filament_multitool_ramming_volume",
            "filament_multitool_ramming_flow",
        ] {
            if let Some(ConfigValue::List(items)) = config.get(key) {
                for index in 0..items.len() {
                    tool_indices.insert(index as u32);
                }
            }
        }
        for tool in 0..slicer_sdk::host::tool_count() {
            tool_indices.insert(tool);
        }
        let mut minimal_purge = BTreeMap::new();
        let mut ramming_params = BTreeMap::new();
        for &tool in &tool_indices {
            if let Some(value) = config
                .for_tool(tool)
                .and_then(|view| view.get_float("filament_minimal_purge_on_wipe_tower"))
            {
                minimal_purge.insert(tool, value as f32);
            }
            ramming_params.insert(
                tool,
                ToolRamming::from_config(config, tool, single_extruder_multi_material),
            );
        }
        let default_ramming = ToolRamming::from_config(config, 0, single_extruder_multi_material);

        // Per-extruder `extruder_printable_area` (canonical
        // `ConfigOptionPointsGroups` serialization: groups joined with `#`, each
        // group comma-separated `x0xy0` points).
        let mut extruder_printable_areas: BTreeMap<u32, Vec<(f32, f32)>> = BTreeMap::new();
        for extruder in config.extruder_view_indices() {
            if let Some(child) = config.for_extruder(extruder) {
                if let Some(value) = child.get("extruder_printable_area") {
                    let points = match value {
                        ConfigValue::String(text) if text.contains('#') => text
                            .split('#')
                            .nth(extruder as usize)
                            .map(parse_points_group)
                            .unwrap_or_default(),
                        other => parse_points_value(other),
                    };
                    extruder_printable_areas.insert(extruder, points);
                }
            }
        }
        if extruder_printable_areas.is_empty() {
            if let Some(value) = config.get("extruder_printable_area") {
                match value {
                    ConfigValue::String(text) => {
                        for (index, group) in text.split('#').enumerate() {
                            extruder_printable_areas
                                .insert(index as u32, parse_points_group(group));
                        }
                    }
                    ConfigValue::List(items)
                        if items
                            .iter()
                            .all(|item| matches!(item, ConfigValue::String(_))) =>
                    {
                        let groups: Vec<&str> = items
                            .iter()
                            .filter_map(|item| match item {
                                ConfigValue::String(text) => Some(text.as_str()),
                                _ => None,
                            })
                            .collect();
                        if groups
                            .iter()
                            .any(|group| group.contains(',') || group.contains('#'))
                        {
                            let mut index = 0u32;
                            for group in groups {
                                for piece in group.split('#') {
                                    extruder_printable_areas
                                        .insert(index, parse_points_group(piece));
                                    index += 1;
                                }
                            }
                        } else {
                            extruder_printable_areas.insert(0, parse_points_value(value));
                        }
                    }
                    other => {
                        extruder_printable_areas.insert(0, parse_points_value(other));
                    }
                }
            }
        }
        let extruder_printable_height_fallback = config
            .get_float("extruder_printable_height")
            .map(|v| v as f32)
            .unwrap_or(0.0);
        let mut extruder_printable_height: BTreeMap<u32, f32> = BTreeMap::new();
        for extruder in config.extruder_view_indices() {
            if let Some(value) = config
                .for_extruder(extruder)
                .and_then(|view| view.get_float("extruder_printable_height"))
            {
                extruder_printable_height.insert(extruder, value as f32);
            }
        }
        if let Some(ConfigValue::List(items)) = config.get("extruder_printable_height") {
            for (index, item) in items.iter().enumerate() {
                if let Some(value) = config_value_f32(item) {
                    extruder_printable_height
                        .entry(index as u32)
                        .or_insert(value);
                }
            }
        }

        let belt_floor = slicer_sdk::belt_floor::BeltFloor::from_config(config)?;
        // Canonical `PrintConfig.cpp` (`init_fff_params`) defaults: infill and
        // objects off, support on. The non-bool/absent spelling falls to the
        // canonical default (the declared schema type is `bool`).
        let flush_into_infill = match config.get("flush_into_infill") {
            Some(ConfigValue::Bool(value)) => *value,
            _ => false,
        };
        let flush_into_support = match config.get("flush_into_support") {
            Some(ConfigValue::Bool(value)) => *value,
            _ => true,
        };
        let flush_into_objects = match config.get("flush_into_objects") {
            Some(ConfigValue::Bool(value)) => *value,
            _ => false,
        };
        let belt_purge_tower_enabled = config.get_bool("belt_purge_tower_enabled").unwrap_or(false);

        let infill_gap_percent = read_percent(
            config,
            "prime_tower_infill_gap",
            DEFAULT_PRIME_TOWER_INFILL_GAP,
        );
        let bridging = config
            .get_float("wipe_tower_bridging")
            .map(|v| v as f32)
            .unwrap_or(DEFAULT_WIPE_TOWER_BRIDGING);
        let no_sparse_layers = config
            .get_bool("wipe_tower_no_sparse_layers")
            .unwrap_or(false);
        let skip_points = config.get_bool("prime_tower_skip_points").unwrap_or(true);
        let wipe_tower_filament = config.get_int("wipe_tower_filament").unwrap_or(0);
        let timelapse_smooth = parse_timelapse_smooth(config)?;
        let brim_width = config
            .get_float("prime_tower_brim_width")
            .map(|v| v as f32)
            .unwrap_or(DEFAULT_PRIME_TOWER_BRIM_WIDTH);
        let enable_framework = config
            .get_bool("prime_tower_enable_framework")
            .unwrap_or(false);
        let layer_height_override = config
            .get_float("layer_height")
            .map(|v| v as f32)
            .filter(|v| *v > 0.0);
        let bed_exclude_area = match float_list_from_config(config, "bed_exclude_area") {
            Some(raw) if raw.len() >= 6 && raw.len().is_multiple_of(2) => raw
                .chunks(2)
                .map(|pair| (pair[0] as f32, pair[1] as f32))
                .collect(),
            _ => Vec::new(),
        };
        let filament_prime_volume = read_tool_float_map(config, "filament_prime_volume");
        let interface_features = config
            .get_bool("enable_tower_interface_features")
            .unwrap_or(false);
        let ramming = config.get_bool("enable_filament_ramming").unwrap_or(true);
        let flat_ironing = config.get_bool("prime_tower_flat_ironing").unwrap_or(false);
        let tower_interface_pre_extrusion_dist =
            read_tool_float_map(config, "filament_tower_interface_pre_extrusion_dist");
        let tower_interface_pre_extrusion_length =
            read_tool_float_map(config, "filament_tower_interface_pre_extrusion_length");
        let tower_interface_purge_volume =
            read_tool_float_map(config, "filament_tower_interface_purge_volume");
        let tower_ironing_area = read_tool_float_map(config, "filament_tower_ironing_area");
        let wall_type = parse_wall_type(config)?;
        let cone_angle = config
            .get_float("wipe_tower_cone_angle")
            .map(|v| v as f32)
            .unwrap_or(DEFAULT_CONE_ANGLE);
        let rib_width = config
            .get_float("wipe_tower_rib_width")
            .map(|v| v as f32)
            .unwrap_or(DEFAULT_RIB_WIDTH);
        let extra_rib_length = config
            .get_float("wipe_tower_extra_rib_length")
            .map(|v| v as f32)
            .unwrap_or(DEFAULT_EXTRA_RIB_LENGTH);
        let fillet_wall = config.get_bool("wipe_tower_fillet_wall").unwrap_or(true);
        let rotation_angle = config
            .get_float("wipe_tower_rotation_angle")
            .map(|v| v as f32)
            .unwrap_or(0.0);
        let extra_flow_percent =
            read_percent(config, "wipe_tower_extra_flow", DEFAULT_EXTRA_FLOW_PERCENT);
        let prime_volume_mode = parse_prime_volume_mode(config)?;
        // `flush_multiplier_fast` is per-extruder (`VectorScope::Extruder`):
        // collect over the host topology, reading each extruder child view and
        // falling back to the root value (scalar fixtures / global-only input).
        let flush_multiplier_fast: Vec<f32> = (0..slicer_sdk::host::extruder_count().max(1))
            .map(|extruder| {
                config
                    .for_extruder(extruder)
                    .and_then(|view| view.get("flush_multiplier_fast"))
                    .or_else(|| config.get("flush_multiplier_fast"))
                    .and_then(config_value_f32)
                    .unwrap_or(DEFAULT_FLUSH_MULTIPLIER_FAST)
            })
            .collect();

        Ok(Self {
            tower_x,
            tower_y,
            tower_width,
            purge_volume,
            line_width,
            enabled,
            retract_length,
            printable_area,
            flush_volumes,
            flush_multiplier,
            grab_length,
            minimal_purge,
            minimal_purge_fallback,
            single_extruder_multi_material,
            ramming_params,
            default_ramming,
            extruder_printable_areas,
            extruder_printable_height,
            extruder_printable_height_fallback,
            belt_floor,
            flush_into_infill,
            flush_into_support,
            flush_into_objects,
            belt_purge_tower_enabled,
            infill_gap_percent,
            bridging,
            no_sparse_layers,
            skip_points,
            wipe_tower_filament,
            timelapse_smooth,
            brim_width,
            enable_framework,
            layer_height_override,
            bed_exclude_area,
            filament_prime_volume,
            interface_features,
            ramming,
            flat_ironing,
            tower_interface_pre_extrusion_dist,
            tower_interface_pre_extrusion_length,
            tower_interface_purge_volume,
            tower_ironing_area,
            wall_type,
            cone_angle,
            rib_width,
            extra_rib_length,
            fillet_wall,
            rotation_angle,
            extra_flow_percent,
            prime_volume_mode,
            flush_multiplier_fast,
        })
    }

    /// `wipe_tower_extra_flow` as a multiplier (`percent / 100.0`).
    fn effective_flow(&self) -> f32 {
        self.extra_flow_percent / 100.0
    }

    /// Effective purge line width in mm:
    /// `line_width * (wipe_tower_extra_flow / 100.0)`.
    fn effective_width(&self) -> f32 {
        self.line_width * self.effective_flow()
    }

    /// Place a tower-local/world point through the footprint rotation about
    /// `(tower_x, tower_y)`: `origin + R(θ) · (p - origin)`.
    /// At `0.0` this is an exact identity (`GCode.cpp::transform_wt_pt`).
    fn place(&self, p: (f32, f32)) -> (f32, f32) {
        if self.rotation_angle == 0.0 {
            return p;
        }
        let theta = self.rotation_angle.to_radians();
        let (sin_theta, cos_theta) = theta.sin_cos();
        let dx = p.0 - self.tower_x;
        let dy = p.1 - self.tower_y;
        (
            self.tower_x + dx * cos_theta - dy * sin_theta,
            self.tower_y + dx * sin_theta + dy * cos_theta,
        )
    }

    /// `WipeTower2::get_wipe_tower_cone_base` x-scaling factor; `1.0` below the
    /// diagonal threshold.
    fn cone_support_scale(width: f32, height: f32, depth: f32, angle_deg: f32) -> f32 {
        let r = (angle_deg / 2.0).to_radians().tan() * height;
        let fake_width = 0.66 * width;
        let diag = (fake_width / 2.0).hypot(depth / 2.0);
        if r > diag && fake_width > 0.0 && depth > 0.0 && diag > 0.0 {
            let w = fake_width;
            let sin = 0.5 * depth / diag;
            let tan = depth / w;
            let t = (r - diag) * sin;
            (w / 2.0 + t / tan + t * tan) / (w / 2.0)
        } else {
            1.0
        }
    }

    /// Closed cone wall (`WipeTower2::generate_support_cone_wall`): two
    /// symmetric 40-segment arcs (top `ru → lu`, mirrored bottom `ld → rd`)
    /// centered on `(x + w/2, y + d/2)` with radius
    /// `tan(cone_angle / 2) * (tower_top_z - z)`. Degenerates to the rectangle
    /// corners below `r > 0.5 * d + 0.01`.
    fn cone_polygon(
        &self,
        x0: f32,
        y0: f32,
        w: f32,
        d: f32,
        z: f32,
        tower_top_z: f32,
    ) -> Vec<(f32, f32)> {
        let rectangle = vec![(x0, y0), (x0 + w, y0), (x0 + w, y0 + d), (x0, y0 + d)];
        if w <= 0.0 || d <= 0.0 {
            return rectangle;
        }
        let r = (self.cone_angle / 2.0).to_radians().tan() * (tower_top_z - z);
        if self.cone_angle <= 0.0 || r <= 0.5 * d + 0.01 {
            return rectangle;
        }
        let alpha_start = ((0.5 * d) / r).asin();
        if !alpha_start.is_finite() {
            return rectangle;
        }
        let support_scale = Self::cone_support_scale(w, tower_top_z, d, self.cone_angle);
        let center = (x0 + 0.5 * w, y0 + 0.5 * d);
        let delta = (std::f32::consts::PI - 2.0 * alpha_start) / 40.0;
        let mut arc_top: Vec<(f32, f32)> = Vec::new();
        let mut alpha = alpha_start;
        while alpha < std::f32::consts::PI - alpha_start + 0.001 {
            arc_top.push((
                center.0 + r * alpha.cos() / support_scale,
                center.1 + r * alpha.sin(),
            ));
            alpha += delta;
        }
        if arc_top.is_empty() {
            return rectangle;
        }
        let mut poly = Vec::with_capacity(arc_top.len() * 2 + 4);
        poly.push((x0 + w, y0 + d)); // ru
        poly.extend(arc_top.iter().copied());
        poly.push((x0, y0 + d)); // lu
        poly.push((x0, y0)); // ld
        for &(px, py) in arc_top.iter().rev() {
            poly.push((px, 2.0 * center.1 - py));
        }
        poly.push((x0 + w, y0)); // rd
        poly
    }

    /// Closed rib wall (`WipeTower2::generate_rib_polygon` +
    /// `generate_support_rib_wall`): footprint rectangle unioned with two
    /// thickened diagonals clamped to `min(d, w) / 2`, extended by the
    /// height-tapered extra length, optionally corner-rounded (rib-only).
    fn rib_polygon(
        &self,
        x0: f32,
        y0: f32,
        w: f32,
        d: f32,
        z: f32,
        tower_top_z: f32,
    ) -> Vec<(f32, f32)> {
        let rectangle = vec![(x0, y0), (x0 + w, y0), (x0 + w, y0 + d), (x0, y0 + d)];
        if w <= 0.0 || d <= 0.0 {
            return rectangle;
        }
        let diagonal = w.hypot(d);
        let rib_length = (diagonal + self.extra_rib_length).max(diagonal);
        let effective_rib_width = self.rib_width.min(d.min(w) / 2.0).max(0.0);
        if effective_rib_width <= 0.0 {
            return rectangle;
        }
        let half_width = 0.5 * effective_rib_width;
        let taper = if tower_top_z > 0.0 {
            (tower_top_z - z).abs() / tower_top_z
        } else {
            0.0
        };
        let extra_extension = ((rib_length - diagonal) / 2.0).max(0.0) * taper;
        let bar_1 = rib_bar((x0, y0), (x0 + w, y0 + d), half_width, extra_extension);
        let bar_2 = rib_bar((x0 + w, y0), (x0, y0 + d), half_width, extra_extension);
        let mut poly = union_polygons(&[rectangle.clone(), bar_1, bar_2]);
        if poly.len() >= 3 && self.fillet_wall {
            let rounded = round_corners(&poly, 2.0, 30.0_f32.to_radians());
            // `generate_support_rib_wall` unions the rounded rib wall back with
            // the plain footprint so the box is never eaten.
            poly = union_polygons(&[rectangle, rounded]);
        }
        poly
    }

    /// Closed wall ring for layer `z` with planned `layer_depth` and taper
    /// reference `tower_top_z` (closed: first vertex repeated at the end).
    pub fn wall_loop(&self, z: f32, layer_depth: f32, tower_top_z: f32) -> Vec<(f32, f32)> {
        let w = self.tower_width;
        let d = layer_depth;
        let x0 = self.tower_x;
        let y0 = self.tower_y;
        let mut ring = match self.wall_type {
            WallType::Rectangle => vec![(x0, y0), (x0 + w, y0), (x0 + w, y0 + d), (x0, y0 + d)],
            WallType::Cone => self.cone_polygon(x0, y0, w, d, z, tower_top_z),
            WallType::Rib => self.rib_polygon(x0, y0, w, d, z, tower_top_z),
        };
        if ring.is_empty() {
            return ring;
        }
        let first = ring[0];
        let last = *ring.last().expect("ring non-empty");
        if (first.0 - last.0).abs() > 1e-6 || (first.1 - last.1).abs() > 1e-6 {
            ring.push(first);
        }
        ring
    }

    /// Per-incoming-tool `filament_tower_interface_pre_extrusion_dist` (mm),
    /// defaulting to canonical `10.0` when the key is absent.
    fn pre_extrusion_dist_for(&self, tool: u32) -> f32 {
        self.tower_interface_pre_extrusion_dist
            .get(&tool)
            .copied()
            .unwrap_or(DEFAULT_TOWER_INTERFACE_PRE_EXTRUSION_DIST)
    }

    /// Per-incoming-tool `filament_tower_interface_pre_extrusion_length` (mm),
    /// defaulting to canonical `0.0` when the key is absent.
    fn pre_extrusion_length_for(&self, tool: u32) -> f32 {
        self.tower_interface_pre_extrusion_length
            .get(&tool)
            .copied()
            .unwrap_or(DEFAULT_TOWER_INTERFACE_PRE_EXTRUSION_LENGTH)
    }

    /// Per-incoming-tool `filament_tower_interface_purge_volume` (mm^3),
    /// defaulting to canonical `20.0` when the key is absent.
    fn interface_purge_volume_for(&self, tool: u32) -> f32 {
        self.tower_interface_purge_volume
            .get(&tool)
            .copied()
            .unwrap_or(DEFAULT_TOWER_INTERFACE_PURGE_VOLUME)
    }

    /// Per-incoming-tool `filament_tower_ironing_area` (mm^2), defaulting to
    /// canonical `4.0` when the key is absent.
    fn ironing_area_for(&self, tool: u32) -> f32 {
        self.tower_ironing_area
            .get(&tool)
            .copied()
            .unwrap_or(DEFAULT_TOWER_IRONING_AREA)
    }

    /// Scan-line pitch in mm:
    /// `(prime_tower_infill_gap / 100) * effective_width`, where
    /// `effective_width = line_width * (wipe_tower_extra_flow / 100)`.
    /// Canonical default `150%` at `line_width = 0.4`, extra flow `100%`
    /// yields `0.6` mm.
    pub fn scan_pitch(&self) -> f32 {
        (self.infill_gap_percent / 100.0) * self.effective_width()
    }

    /// Canonical `WipeTower::get_auto_brim_by_height`.
    pub fn auto_brim_width(top_z: f32) -> f32 {
        if top_z < 100.0 {
            top_z / 100.0 * 8.0
        } else {
            8.0
        }
    }

    /// Brim loop spacing: `line_width - layer_height * (1 - PI / 4)`.
    pub fn brim_spacing(&self, layer_height: f32) -> f32 {
        self.line_width - layer_height * (1.0 - std::f32::consts::FRAC_PI_4)
    }

    /// Effective brim width at the print's top Z (auto formula when negative).
    pub fn effective_brim_width(&self, top_z: f32) -> f32 {
        if self.brim_width < 0.0 {
            Self::auto_brim_width(top_z)
        } else {
            self.brim_width
        }
    }

    /// Number of outward brim loops on the first tower layer.
    pub fn brim_loops(&self, top_z: f32, layer_height: f32) -> usize {
        let spacing = self.brim_spacing(layer_height);
        if spacing <= 0.0 {
            return 0;
        }
        let width = self.effective_brim_width(top_z);
        if width <= 0.0 {
            return 0;
        }
        ((width + spacing / 2.0) / spacing).floor().max(0.0) as usize
    }

    /// Brim extent in mm: `loops_num * spacing`.
    pub fn brim_extent(&self, top_z: f32, layer_height: f32) -> f32 {
        self.brim_loops(top_z, layer_height) as f32 * self.brim_spacing(layer_height)
    }

    /// Canonical `WipeTower::get_limit_depth_by_height`.
    fn limit_depth_by_height(max_height: f32) -> f32 {
        const TABLE: [(f32, f32); 4] = [(5.0, 5.0), (100.0, 20.0), (250.0, 40.0), (350.0, 60.0)];
        if max_height <= TABLE[0].0 {
            return TABLE[0].1;
        }
        for pair in TABLE.windows(2) {
            let (h0, d0) = pair[0];
            let (h1, d1) = pair[1];
            if max_height <= h1 {
                return d0 + (max_height - h0) / (h1 - h0) * (d1 - d0);
            }
        }
        TABLE[TABLE.len() - 1].1
    }

    /// Whether smooth timelapse mode is active (requires the tower enabled).
    pub fn smooth_timelapse_enabled(&self) -> bool {
        self.enabled && self.timelapse_smooth
    }

    /// Emitted depth (y-extent, in millimetres) of one purge box for a tool
    /// change: `rows * pitch`, where `rows = trunc(volume / cross_section) + 1`
    /// is the scan-line row count and `pitch = scan_pitch()` (canonical
    /// `WipeTower2::get_wipe_depth`).
    fn block_depth_for(&self, layer_height: f32, volume: f32) -> f32 {
        let cross_section = self.effective_width() * layer_height * self.tower_width;
        let pitch = self.scan_pitch();
        if cross_section <= 0.0 || pitch <= 0.0 {
            return 0.0;
        }
        let rows = (volume / cross_section).trunc() + 1.0;
        rows * pitch
    }

    /// Layer height used for layer `idx`: the host `layer_height` override
    /// when present, else the Δz from the previous layer.
    fn layer_height_for(&self, layers: &[LayerCollectionView], idx: usize) -> f32 {
        if let Some(layer_height) = self.layer_height_override {
            return layer_height;
        }
        if idx > 0 {
            let dz = layers[idx].z() - layers[idx - 1].z();
            if dz > 0.0 {
                dz
            } else {
                DEFAULT_LAYER_HEIGHT
            }
        } else {
            DEFAULT_LAYER_HEIGHT
        }
    }

    /// Plan per-layer tower depths: block tiling depths, framework uniformity,
    /// canonical `WipeTower2::plan_tower` backward max-propagation, idle-layer
    /// membership (`wipe_tower_no_sparse_layers`), and smooth timelapse
    /// equalisation.
    pub fn plan_tower_depths(
        &self,
        layers: &[LayerCollectionView],
    ) -> Result<TowerPlan, ModuleError> {
        let n = layers.len();
        let mut layer_heights = Vec::with_capacity(n);
        let mut tool_change_depths: Vec<Vec<f32>> = Vec::with_capacity(n);
        let mut has_tool_change = vec![false; n];

        for (idx, view) in layers.iter().enumerate() {
            let layer_height = self.layer_height_for(layers, idx);
            layer_heights.push(layer_height);
            let mut changes = view.tool_changes().to_vec();
            changes.sort_by_key(|tc| tc.after_entity_index);
            let mut depths = Vec::with_capacity(changes.len());
            for tc in &changes {
                let absorbed = self.wiping_volume_for(
                    view.ordered_entities(),
                    tc.after_entity_index,
                    tc.to_tool,
                    layer_height,
                );
                let effective = self.effective_purge_volume(tc.from_tool, tc.to_tool, absorbed);
                depths.push(
                    self.ramming_depth_for(tc.from_tool, layer_height)
                        + self.block_depth_for(layer_height, effective),
                );
            }
            has_tool_change[idx] = !changes.is_empty();
            tool_change_depths.push(depths);
        }

        let smooth = self.smooth_timelapse_enabled();
        let any_tool_change = has_tool_change.iter().any(|flag| *flag);
        if !any_tool_change && !smooth {
            return Ok(TowerPlan {
                layer_depths: vec![0.0; n],
                max_depth: 0.0,
                emit_body: vec![false; n],
                body_layers: Vec::new(),
                tool_change_depths,
                layer_heights,
                smooth,
            });
        }

        let mut raw_depths: Vec<f32> = tool_change_depths
            .iter()
            .map(|depths| depths.iter().sum())
            .collect();
        let top_z = layers.last().map(|layer| layer.z()).unwrap_or(0.0);
        if smooth {
            let min_depth = Self::limit_depth_by_height(top_z);
            for depth in &mut raw_depths {
                if *depth <= 0.0 {
                    *depth = min_depth;
                }
            }
        }

        // `prime_tower_enable_framework`: force every tower layer to the
        // first tower layer's depth (`WipeTower::generate_wipe_tower_blocks`).
        if self.enable_framework {
            if let Some(&first_depth) = raw_depths.first() {
                for depth in raw_depths.iter_mut().skip(1) {
                    *depth = first_depth;
                }
            }
        }

        // Canonical `WipeTower2::plan_tower` backward max-propagation: the
        // planned depth of each layer starts at zero and is raised by every
        // layer above it, then clamped to at least its own toolchanges_depth.
        let line_width = self.line_width;
        let mut max_depth = 0.0_f32;
        let mut depths = vec![0.0_f32; n];
        for layer_index in (0..n).rev() {
            let this_layer_depth = depths[layer_index].max(raw_depths[layer_index]);
            depths[layer_index] = this_layer_depth;
            if this_layer_depth > max_depth - line_width {
                max_depth = this_layer_depth + line_width;
            }
            for lower in 0..layer_index {
                if depths[lower] - this_layer_depth < 2.0 * line_width {
                    depths[lower] = this_layer_depth;
                }
            }
        }

        if smooth {
            let equalised = depths.first().copied().unwrap_or(0.0);
            depths.fill(equalised);
            max_depth = if equalised > 0.0 {
                equalised + line_width
            } else {
                0.0
            };
        }

        let mut emit_body = vec![false; n];
        let mut body_layers = Vec::new();
        for idx in 0..n {
            let emit = if smooth {
                true
            } else if self.no_sparse_layers {
                has_tool_change[idx]
            } else {
                depths[idx] > 0.0
            };
            if emit {
                emit_body[idx] = true;
                body_layers.push(idx);
            }
        }

        Ok(TowerPlan {
            layer_depths: depths,
            max_depth,
            emit_body,
            body_layers,
            tool_change_depths,
            layer_heights,
            smooth,
        })
    }

    /// Total number of tools in this print: the highest tool referenced by
    /// layers/entities or the host topology, at least 1.
    fn print_tool_count(&self, layers: &[LayerCollectionView]) -> u32 {
        let mut max_tool = 0_u32;
        for view in layers {
            for entity in view.ordered_entities() {
                max_tool = max_tool.max(entity.tool_index);
                if let Some(tool) = entity.path.tool_index {
                    max_tool = max_tool.max(tool);
                }
            }
            for tc in view.tool_changes() {
                max_tool = max_tool.max(tc.from_tool).max(max_tool.max(tc.to_tool));
            }
        }
        (max_tool + 1).max(slicer_sdk::host::tool_count()).max(1)
    }

    /// Spacing between grid-infill lines: solid at the scan pitch on the first
    /// tower layer; sparse at `max(pitch, wipe_tower_bridging)` later, falling
    /// back to the pitch floor when the inner depth is shallower than the
    /// bridging span.
    fn grid_spacing_for(&self, first_tower_layer: bool, inner_depth: f32) -> f32 {
        let pitch = self.scan_pitch();
        if first_tower_layer {
            return pitch;
        }
        let bridging = self.bridging.max(pitch);
        if inner_depth < bridging {
            pitch
        } else {
            bridging
        }
    }

    /// Whether `role` is a flush-into subject under the active flags.
    ///
    /// Canonical `WipingExtrusions::is_overriddable` opens only
    /// `erInternalInfill` (this tree's `SparseInfill`) under
    /// `flush_into_infill`, and any object role under `flush_into_objects`;
    /// `WipingExtrusions::is_support_overriddable` gates the support roles
    /// behind `flush_into_support`. Bridges are never flush-into targets
    /// (DEV-186(c)); the tower's own `WipeTower`/`PrimeTower` roles are never
    /// absorbed.
    fn counts_for_role(&self, role: &ExtrusionRole) -> bool {
        if matches!(
            role,
            ExtrusionRole::BridgeInfill
                | ExtrusionRole::InternalBridgeInfill
                | ExtrusionRole::WipeTower
                | ExtrusionRole::PrimeTower
        ) {
            return false;
        }
        if matches!(
            role,
            ExtrusionRole::SupportMaterial
                | ExtrusionRole::SupportInterface
                | ExtrusionRole::SupportBaseInterface
        ) {
            return self.flush_into_support;
        }
        if self.flush_into_objects {
            return true;
        }
        self.flush_into_infill && matches!(role, ExtrusionRole::SparseInfill)
    }

    /// Compute how much purge volume (mm³) is absorbed by flush-into targets
    /// (objects, infill, support) following tool change `tc` on this layer:
    /// the extruded volume of every entity positioned after
    /// `after_entity_index` that belongs to `to_tool` and holds a role accepted
    /// by [`Self::counts_for_role`].
    fn wiping_volume_for(
        &self,
        entities: &[PrintEntity],
        after_entity_index: u32,
        to_tool: u32,
        layer_height: f32,
    ) -> f32 {
        if !(self.flush_into_infill || self.flush_into_support || self.flush_into_objects)
            || layer_height <= 0.0
        {
            return 0.0;
        }
        let start = (after_entity_index as usize).saturating_add(1);
        let mut absorbed = 0.0_f32;
        for entity in entities.iter().skip(start) {
            if entity.tool_index != to_tool || !self.counts_for_role(&entity.role) {
                continue;
            }
            absorbed += entity_volume(&entity.path, layer_height);
        }
        absorbed
    }

    /// Generate purge paths for a single tool change.
    ///
    /// Returns `(ExtrusionPath3D, RegionKey)` pairs in the order:
    /// 1. Travel-to-tower entity (zero E)
    /// 2. Rectilinear scan-line wall entities — `rows = trunc(purge_volume /
    ///    cross_section) + 1` full-width rows at `scan_pitch()` pitch (canonical
    ///    `WipeTower2::get_wipe_depth`'s `int(...) + 1` rounding), so one tool
    ///    change lays down `rows * cross_section` mm³ exactly once, with no
    ///    second extrusion source.
    ///
    /// The retract that physically must precede `T<n>` is synthesized
    /// host-side in `crates/slicer-gcode/src/emit.rs` (`emit_instance`, via
    /// `retract_length_for_tool`) because `insert_entity_at` positions module
    /// entities AFTER the tool-change reference index, while a correct retract
    /// must come BEFORE it. The host emitter consults
    /// `resolved_config.retract_length` for the negative-E amount; this
    /// module's `retract_length` field is retained for future builder
    /// primitives that can place a real `TravelRetract` from the module side
    /// (see packet 58 tool-rotation scheduling contract follow-up (i), DEV-054
    /// closed).
    ///
    /// The purge volume is per filament pair: `tc` selects the
    /// `flush_volumes_matrix` entry for this tool change (see
    /// [`WipeTower::purge_volume_for`]), minus any volume absorbed by
    /// `flush_into_*` targets.
    #[cfg(test)]
    fn generate_purge_paths(
        &self,
        z: f32,
        layer_height: f32,
        global_layer_index: u32,
        _tc: &slicer_ir::ToolChange,
        purge_volume: f32,
    ) -> Vec<(ExtrusionPath3D, RegionKey)> {
        self.generate_purge_paths_in_block(
            z,
            layer_height,
            global_layer_index,
            _tc,
            purge_volume,
            0.0,
        )
    }

    /// Generate one tool change's purge box starting at `block_start_depth` mm
    /// above `tower_y`.
    ///
    /// Multiple tool changes on the same layer tile disjointly by accumulating
    /// each block's `rows * pitch` depth in ascending `after_entity_index`
    /// order. Each scan row is `pitch = scan_pitch()` apart and the box depth
    /// is `rows * pitch` (canonical `WipeTower2::get_wipe_depth` with row count
    /// `trunc(volume / cross_section) + 1`).
    ///
    /// Fixed within-block entity order (packet 03):
    /// `travel -> lead-in extrusion -> ramming zigzag -> scan lines -> ironing`.
    fn generate_purge_paths_in_block(
        &self,
        z: f32,
        layer_height: f32,
        global_layer_index: u32,
        tc: &slicer_ir::ToolChange,
        purge_volume: f32,
        block_start_depth: f32,
    ) -> Vec<(ExtrusionPath3D, RegionKey)> {
        let effective_flow = self.effective_flow();
        let effective_width = self.effective_width();
        let cross_section = effective_width * layer_height * self.tower_width;
        let pitch = self.scan_pitch();
        if cross_section <= 0.0 || pitch <= 0.0 {
            return Vec::new();
        }

        let region_key = RegionKey {
            global_layer_index,
            object_id: "__wipe_tower__".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        };

        let line_width = self.line_width;
        let x_min = self.tower_x;
        let x_max = self.tower_x + self.tower_width;
        let rows = (purge_volume / cross_section).trunc() + 1.0;
        let depth = rows * pitch;
        let ramming_depth = self.ramming_depth_for(tc.from_tool, layer_height);
        let y_min = self.tower_y + block_start_depth;
        let wipe_y_min = y_min + ramming_depth;
        let y_max = wipe_y_min + depth;
        let entry_y = y_min + line_width / 2.0;
        let block_row_y = wipe_y_min + line_width / 2.0;
        let incoming_tool = tc.to_tool;

        let point = |x: f32, y: f32, width: f32, flow_factor: f32| {
            let (px, py) = self.place((x, y));
            Point3WithWidth {
                x: px,
                y: py,
                z,
                width,
                flow_factor,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            }
        };
        let make_path = |points: Vec<Point3WithWidth>, role: ExtrusionRole| ExtrusionPath3D {
            points,
            role,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        };

        let mut pairs: Vec<(ExtrusionPath3D, RegionKey)> = Vec::new();

        // ── 1. Travel-to-tower entity ────────────────────────────────────────
        // A zero-E move (flow_factor = 0.0). With interface features on, the
        // travel spans `filament_tower_interface_pre_extrusion_dist` into the
        // block start; with the gate off it is the packet-20 zero-length
        // origin travel verbatim.
        let travel_points = if self.interface_features {
            let dist = self.pre_extrusion_dist_for(incoming_tool).max(0.0);
            vec![
                point(x_min - dist, entry_y, line_width, 0.0),
                point(x_min, entry_y, line_width, 0.0),
            ]
        } else {
            vec![
                point(self.tower_x, self.tower_y, line_width, 0.0),
                point(self.tower_x, self.tower_y, line_width, 0.0),
            ]
        };
        pairs.push((
            make_path(travel_points, ExtrusionRole::WipeTower),
            region_key.clone(),
        ));

        // ── 2. Interface lead-in extrusion ───────────────────────────────────
        // `WipeTower2::tool_change` extrudes the per-tool lead-in length when
        // interface features are active, clamped to the tower x-extent.
        if self.interface_features {
            let lead_in_len = self
                .pre_extrusion_length_for(incoming_tool)
                .clamp(0.0, self.tower_width);
            if lead_in_len > 0.0 {
                pairs.push((
                    make_path(
                        vec![
                            point(x_min, entry_y, line_width, 1.0),
                            point(x_min + lead_in_len, entry_y, line_width, 1.0),
                        ],
                        ExtrusionRole::WipeTower,
                    ),
                    region_key.clone(),
                ));
            }
        }

        // ── 3. Ramming zigzag ────────────────────────────────────────────────
        // `WipeTower2::set_toolchange` reserves `ramming_depth` ahead of the
        // wipe rows and `toolchange_Unload` steps `ram_y_step` per ramming
        // line; the port's zigzag spans the block's leading `ram_y_step` band
        // when `tool_ramming_enabled(old_tool)` (zero extra entities otherwise).
        if self.tool_ramming_enabled(tc.from_tool) {
            let ram_y_step = self.ram_y_step_for(tc.from_tool);
            if ram_y_step > 0.0 {
                pairs.push((
                    make_path(
                        vec![
                            point(x_min, y_min, line_width, 1.0),
                            point(x_max, y_min, line_width, 1.0),
                            point(x_max, y_min + ram_y_step, line_width, 1.0),
                            point(x_min, y_min + ram_y_step, line_width, 1.0),
                        ],
                        ExtrusionRole::WipeTower,
                    ),
                    region_key.clone(),
                ));
            }
        }

        // ── 4. Rectilinear scan-line purge entities ──────────────────────────
        let mut y = block_row_y;
        let mut forward = true;

        while y < y_max {
            let (start_x, end_x) = if forward {
                (x_min, x_max)
            } else {
                (x_max, x_min)
            };

            pairs.push((
                make_path(
                    vec![
                        point(start_x, y, effective_width, effective_flow),
                        point(end_x, y, effective_width, effective_flow),
                    ],
                    ExtrusionRole::WipeTower,
                ),
                region_key.clone(),
            ));

            forward = !forward;
            y += pitch;
        }

        // ── 5. Trailing flat ironing pass ────────────────────────────────────
        // `prime_tower_flat_ironing` combined with interface features emits a
        // trailing `ExtrusionRole::Ironing` boustrophedon pass over the
        // trailing `(filament_tower_ironing_area / tower_width).min(depth)` mm
        // of the block at the block's scan pitch.
        if self.interface_features && self.flat_ironing {
            let area = self.ironing_area_for(incoming_tool).max(0.0);
            let span = (area / self.tower_width).min(depth);
            if span > 0.0 {
                let passes = ((span / pitch).floor() as usize) + 1;
                let mut iron_y = y_max - span;
                let mut iron_forward = true;
                for _ in 0..passes {
                    if iron_y > y_max + 1e-4 {
                        break;
                    }
                    let (start_x, end_x) = if iron_forward {
                        (x_min, x_max)
                    } else {
                        (x_max, x_min)
                    };
                    pairs.push((
                        make_path(
                            vec![
                                point(start_x, iron_y, line_width, 1.0),
                                point(end_x, iron_y, line_width, 1.0),
                            ],
                            ExtrusionRole::Ironing,
                        ),
                        region_key.clone(),
                    ));
                    iron_forward = !iron_forward;
                    iron_y += pitch;
                }
            }
        }

        if let Some(belt_floor) = self.belt_floor {
            let mut clipped = Vec::with_capacity(pairs.len());
            for (path, key) in pairs {
                for seg in belt_floor.clip_polyline_above_floor(&path.points, z) {
                    let mut p = path.clone();
                    p.points = seg;
                    clipped.push((p, key.clone()));
                }
            }
            return clipped;
        }

        pairs
    }

    /// Whether the wipe tower is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Tower X position in mm.
    pub fn tower_x(&self) -> f32 {
        self.tower_x
    }

    /// Tower Y position in mm.
    pub fn tower_y(&self) -> f32 {
        self.tower_y
    }

    /// Tower width in mm.
    pub fn tower_width(&self) -> f32 {
        self.tower_width
    }

    /// Flat purge volume in mm^3 (`prime_volume`), used as the fallback when no
    /// `flush_volumes_matrix` is configured.
    pub fn purge_volume(&self) -> f32 {
        self.purge_volume
    }

    /// Purge volume in mm^3 for a `from_tool` -> `to_tool` change.
    ///
    /// Canonical (`WipeTower2::extract_wipe_volumes`) builds `wipe_volumes[from][to]`
    /// from `flush_volumes_matrix` scaled by `flush_multiplier`, and feeds it to
    /// `plan_toolchange`, where it sets the depth of that toolchange's purge box.
    /// This port routes the same value into the scan-line row count of
    /// `generate_purge_paths`; one tool change lays down one volume, with no
    /// second extrusion source.
    ///
    /// Recorded divergences from canonical:
    /// - **No matrix means `prime_volume`, not zero.** Canonical always has a
    ///   matrix (a preset supplies one) and zeroes it unless
    ///   `purge_in_prime_tower && single_extruder_multi_material` — neither key
    ///   exists in this tree yet (both sit in P02). Falling back to the flat
    ///   `prime_volume` keeps the tower working for prints that configure no
    ///   matrix, instead of silently emitting an empty tower.
    /// - **`flush_multiplier` scales matrix entries only.** Applying it to the
    ///   `prime_volume` fallback would cut every unconfigured print's purge to
    ///   30% of its declared volume, which no key in canonical does.
    /// - **One scalar multiplier, not one per extruder.** Canonical's
    ///   `flush_multiplier` is a `coFloats`; `WipeTower2::extract_wipe_volumes`
    ///   reads `get_at(0)` and `ToolOrdering::prepare_flush_matrices` indexes it
    ///   per nozzle. Per-tool config scoping is inventoried by ticket 118 and
    ///   is not available here; this matches the `WipeTower2` reading.
    /// - **`filament_minimal_purge_on_wipe_tower`** is not applied here but by
    ///   [`effective_purge_volume`](Self::effective_purge_volume), after any
    ///   flush-into volume has been taken off.
    /// - **`grab_length` is a scalar, not canonical's per-extruder `coFloats`**
    ///   (DEV-170). Canonical reads `grab_length.get_at(new_extruder_id)` at
    ///   both read sites; per-tool config scoping is inventoried by ticket 118
    ///   and is not available here, so one value applies to every tool change.
    ///   The reduction applies to the `prime_volume` fallback too — canonical
    ///   always has a matrix, so it has no opinion on the fallback; the grab
    ///   volume is extruded during the change regardless of the purge's source.
    pub fn purge_volume_for(&self, from_tool: u32, to_tool: u32) -> f32 {
        let (from, to) = (from_tool as usize, to_tool as usize);
        let base = match self.flush_volumes.get(from).and_then(|row| row.get(to)) {
            Some(v) => {
                let multiplier = match self.prime_volume_mode {
                    PrimeVolumeMode::Fast => self.flush_multiplier_fast_for(to_tool),
                    PrimeVolumeMode::Default | PrimeVolumeMode::Saving => self.flush_multiplier,
                };
                v * multiplier
            }
            None => match self.prime_volume_mode {
                PrimeVolumeMode::Saving => SAVING_PRIME_VOLUME_MM3,
                PrimeVolumeMode::Default | PrimeVolumeMode::Fast => self.prime_volume_for(to_tool),
            },
        };
        // During the filament change, the extruder extrudes an extra length of
        // `grab_length` for the corresponding detection, so the purge can
        // reduce this length (canonical `GCode.cpp` toolchange path:
        // `wipe_volume = std::max(0.f, wipe_volume - grab_purge_volume)`).
        (base - self.grab_length * GRAB_CROSS_SECTION).max(0.0)
    }

    /// `flush_multiplier_fast` for the incoming tool's mapped extruder
    /// (`Print.cpp::Print::_make_wipe_tower` indexes it by `extruder_id`),
    /// falling back to the first entry, then the canonical default `1.2`.
    fn flush_multiplier_fast_for(&self, to_tool: u32) -> f32 {
        let extruder = slicer_sdk::host::extruder_for_tool(to_tool).unwrap_or(0) as usize;
        self.flush_multiplier_fast
            .get(extruder)
            .or_else(|| self.flush_multiplier_fast.first())
            .copied()
            .unwrap_or(DEFAULT_FLUSH_MULTIPLIER_FAST)
    }

    /// Prime volume fallback for `tool`: its `filament_prime_volume` override
    /// when authored, else the flat `prime_volume`.
    fn prime_volume_for(&self, to_tool: u32) -> f32 {
        self.filament_prime_volume
            .get(&to_tool)
            .copied()
            .unwrap_or(self.purge_volume)
    }

    /// Per-tool `filament_prime_volume` override for `tool`, if authored.
    pub fn filament_prime_volume_for(&self, tool: u32) -> Option<f32> {
        self.filament_prime_volume.get(&tool).copied()
    }

    /// Smallest purge `tool` leaves on the tower: its per-tool
    /// `filament_minimal_purge_on_wipe_tower` value (ADR-0075), falling back to
    /// the root scalar or the canonical default 15.0 mm^3.
    pub fn minimal_purge_for(&self, tool: u32) -> f32 {
        self.minimal_purge
            .get(&tool)
            .copied()
            .unwrap_or(self.minimal_purge_fallback)
    }

    /// Whether `single_extruder_multi_material` selects SEMM ramming.
    pub fn single_extruder_multi_material(&self) -> bool {
        self.single_extruder_multi_material
    }

    /// Per-tool ramming parameters.
    fn ramming_for_tool(&self, tool: u32) -> &ToolRamming {
        self.ramming_params
            .get(&tool)
            .unwrap_or(&self.default_ramming)
    }

    /// Canonical `WipeTower2::tool_ramming_enabled`: SEMM ramming gated by
    /// `enable_filament_ramming`, or multi-tool ramming when not SEMM.
    pub fn tool_ramming_enabled(&self, tool: u32) -> bool {
        (self.single_extruder_multi_material && self.ramming)
            || self.ramming_for_tool(tool).multitool_ramming
    }

    /// `ramming_line_width_multiplicator` for `tool` (first token of
    /// `filament_ramming_parameters` / 100, or 2.0 for multi-tool ramming).
    pub fn ramming_line_width_multiplicator(&self, tool: u32) -> f32 {
        self.ramming_for_tool(tool).line_width_multiplicator
    }

    /// `ramming_step_multiplicator` for `tool` (second token of
    /// `filament_ramming_parameters` / 100, or 1.0 for multi-tool ramming).
    pub fn ramming_step_multiplicator(&self, tool: u32) -> f32 {
        self.ramming_for_tool(tool).step_multiplicator
    }

    /// Multi-tool ramming time (`volume / flow`) for `tool`.
    pub fn multitool_ramming_time(&self, tool: u32) -> f32 {
        self.ramming_for_tool(tool).multitool_time
    }

    /// Canonical `ramming_volume`: `(SEMM ? 0.25 : multitool_ramming_time) *
    /// sum(ramming_speed)` in mm^3.
    pub fn ramming_volume_for(&self, tool: u32) -> f32 {
        let params = self.ramming_for_tool(tool);
        let time_step = if self.single_extruder_multi_material {
            0.25
        } else {
            params.multitool_time
        };
        time_step * params.speed.iter().sum::<f32>()
    }

    /// Ramming row spacing: `line_width * line_width_multiplicator *
    /// step_multiplicator` (mm).
    pub fn ram_y_step_for(&self, tool: u32) -> f32 {
        let params = self.ramming_for_tool(tool);
        self.line_width * params.line_width_multiplicator * params.step_multiplicator
    }

    /// Canonical `WipeTower2::set_toolchange` reserved ramming depth for
    /// `tool` (0.0 when ramming is disabled for it):
    /// `((ramming_volume / (ram_line_width * layer_height * usable_width)) + 1)
    /// * ram_y_step` with `usable_width = prime_tower_width - 3 * line_width`.
    pub fn ramming_depth_for(&self, tool: u32, layer_height: f32) -> f32 {
        if !self.tool_ramming_enabled(tool) {
            return 0.0;
        }
        let params = self.ramming_for_tool(tool);
        let ram_line_width = self.line_width * params.line_width_multiplicator;
        let ram_y_step = ram_line_width * params.step_multiplicator;
        let usable_width = self.tower_width - 3.0 * self.line_width;
        if ram_line_width <= 0.0 || ram_y_step <= 0.0 || layer_height <= 0.0 || usable_width <= 0.0
        {
            return 0.0;
        }
        let volume = self.ramming_volume_for(tool);
        ((volume / (ram_line_width * layer_height * usable_width)).trunc() + 1.0) * ram_y_step
    }

    /// Parsed per-extruder `extruder_printable_area` polygon, if present.
    pub fn extruder_printable_area_for(&self, extruder: u32) -> Option<&[(f32, f32)]> {
        self.extruder_printable_areas
            .get(&extruder)
            .map(Vec::as_slice)
    }

    /// Per-extruder `extruder_printable_height` in mm (0.0 = unset).
    pub fn extruder_printable_height_for(&self, extruder: u32) -> f32 {
        self.extruder_printable_height
            .get(&extruder)
            .copied()
            .unwrap_or(self.extruder_printable_height_fallback)
    }

    /// Canonical `WipeTower::is_valid_last_layer` (`WipeTower.cpp`): false when
    /// the extruder's last layer id matches `layer_id` and the layer z exceeds
    /// its printable height on a multi-extruder print.
    fn is_valid_last_layer(
        &self,
        tool: u32,
        layer_id: u32,
        layer_z: f32,
        last_layer_id: &BTreeMap<u32, u32>,
    ) -> bool {
        if slicer_sdk::host::extruder_count() < 2 {
            return true;
        }
        let extruder_id = slicer_sdk::host::extruder_for_tool(tool).unwrap_or(0);
        let height = self.extruder_printable_height_for(extruder_id);
        if height <= 0.0 {
            return true;
        }
        !(last_layer_id.get(&extruder_id).copied() == Some(layer_id) && layer_z > height)
    }

    /// Volume the tower prints for a tool change once `absorbed` mm^3 went into
    /// flush-into targets: `max(minimum, planned - absorbed)`. Canonical
    /// `Print::_make_wipe_tower` (`Print.cpp`) holds the minimum back from
    /// flush-into, and `WipeTower2` floors every tool change at it.
    ///
    /// With `enable_tower_interface_features` on, the incoming tool's
    /// `filament_tower_interface_purge_volume` replaces the planned purge
    /// volume as the block's volume source (packet 03).
    pub fn effective_purge_volume(&self, from_tool: u32, to_tool: u32, absorbed: f32) -> f32 {
        let planned = if self.interface_features {
            self.interface_purge_volume_for(to_tool)
        } else {
            self.purge_volume_for(from_tool, to_tool)
        };
        (planned - absorbed).max(self.minimal_purge_for(to_tool))
    }

    /// `flush_into_infill` (canonical default false): absorb purge volume into
    /// the incoming tool's sparse (`erInternalInfill`) infill.
    pub fn flush_into_infill(&self) -> bool {
        self.flush_into_infill
    }

    /// `flush_into_support` (canonical default true): absorb purge volume into
    /// the incoming tool's support extrusions.
    pub fn flush_into_support(&self) -> bool {
        self.flush_into_support
    }

    /// `flush_into_objects` (canonical default false): absorb purge volume into
    /// the incoming tool's object extrusions.
    pub fn flush_into_objects(&self) -> bool {
        self.flush_into_objects
    }

    /// Scale applied to `flush_volumes_matrix` entries.
    pub fn flush_multiplier(&self) -> f32 {
        self.flush_multiplier
    }

    /// Grab length in mm (canonical `grab_length`).
    pub fn grab_length(&self) -> f32 {
        self.grab_length
    }

    /// Line width in mm.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Retract length in mm.
    pub fn retract_length(&self) -> f32 {
        self.retract_length
    }
}

impl WipeTower {
    /// Build a point for the module's plain-mm tower geometry.
    fn body_point(&self, x: f32, y: f32, z: f32, flow_factor: f32) -> Point3WithWidth {
        let (px, py) = self.place((x, y));
        Point3WithWidth {
            x: px,
            y: py,
            z,
            width: self.line_width,
            flow_factor,
            overhang_quartile: None,
            dist_to_top_mm: 0.0,
            overhang_distance_mm: None,
        }
    }

    /// Build a WipeTower-role path from `(x, y)` vertices at layer `z`.
    fn body_path(&self, points: &[(f32, f32)], z: f32, flow_factor: f32) -> ExtrusionPath3D {
        ExtrusionPath3D {
            points: points
                .iter()
                .map(|(x, y)| self.body_point(*x, *y, z, flow_factor))
                .collect(),
            role: ExtrusionRole::WipeTower,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        }
    }

    /// Push one body path through the belt-floor clipper when on a belt
    /// printer, then into the anchor-free priority channel.
    fn push_body_path(
        &self,
        output: &mut FinalizationOutputBuilder,
        layer_index: u32,
        path: ExtrusionPath3D,
        tool_index: u32,
        region_key: &RegionKey,
    ) -> Result<(), ModuleError> {
        let priority = ExtrusionRole::WipeTower.default_priority();
        if let Some(belt_floor) = self.belt_floor {
            let z = path.points.first().map(|p| p.z).unwrap_or(0.0);
            for segment in belt_floor.clip_polyline_above_floor(&path.points, z) {
                if segment.len() < 2 {
                    continue;
                }
                let mut clipped = path.clone();
                clipped.points = segment;
                output
                    .push_entity_with_priority(
                        layer_index,
                        clipped,
                        tool_index,
                        region_key.clone(),
                        priority,
                    )
                    .map_err(|e| ModuleError::fatal(4, e))?;
            }
        } else {
            output
                .push_entity_with_priority(
                    layer_index,
                    path,
                    tool_index,
                    region_key.clone(),
                    priority,
                )
                .map_err(|e| ModuleError::fatal(4, e))?;
        }
        Ok(())
    }

    /// Emit canonical `finish_layer` body geometry for one tower layer in
    /// order: inner perimeter -> grid infill -> outer wall -> first-layer brim.
    /// `wall_only` is the smooth timelapse deliverable (outer wall only).
    #[allow(clippy::too_many_arguments)]
    fn emit_finish_layer(
        &self,
        output: &mut FinalizationOutputBuilder,
        layer_index: u32,
        z: f32,
        depth: f32,
        layer_height: f32,
        first_tower_layer: bool,
        wall_only: bool,
        body_tool_index: u32,
        top_z: f32,
        tower_top_z: f32,
    ) -> Result<(), ModuleError> {
        if depth <= 0.0 || self.line_width <= 0.0 || self.tower_width <= 0.0 {
            return Ok(());
        }
        let region_key = RegionKey {
            global_layer_index: layer_index,
            object_id: "__wipe_tower__".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        };
        let x0 = self.tower_x;
        let x1 = self.tower_x + self.tower_width;
        let y0 = self.tower_y;
        let y1 = self.tower_y + depth;

        let inset = self.line_width;
        let ix0 = x0 + inset;
        let ix1 = x1 - inset;
        let iy0 = y0 + inset;
        let iy1 = y1 - inset;
        let has_inner = ix1 > ix0 && iy1 > iy0;

        if !wall_only {
            // 1. Inner perimeter of the sparse section (closed rectangle).
            if has_inner {
                let points = [(ix0, iy0), (ix1, iy0), (ix1, iy1), (ix0, iy1), (ix0, iy0)];
                let path = self.body_path(&points, z, 1.0);
                self.push_body_path(output, layer_index, path, body_tool_index, &region_key)?;
            }

            // 2. Grid infill: horizontal lines at the solid/sparse spacing.
            if has_inner {
                let spacing = self.grid_spacing_for(first_tower_layer, iy1 - iy0);
                if spacing > 0.0 {
                    let mut y = iy0 + spacing * 0.5;
                    while y < iy1 {
                        let path = self.body_path(&[(ix0, y), (ix1, y)], z, 1.0);
                        self.push_body_path(
                            output,
                            layer_index,
                            path,
                            body_tool_index,
                            &region_key,
                        )?;
                        y += spacing;
                    }
                }
            }
        }

        // 3. Outer wall: `wipe_tower_wall_type` selects the closed wall ring
        // (rectangle / cone / rib + optional rib fillet). `prime_tower_skip_points`
        // opens a gap corridor on non-cone walls by dropping the closing repeat,
        // matching canonical `WipeTower2::use_gap_wall` (cone has its own
        // generator with no gap machinery).
        let mut outer_points = self.wall_loop(z, depth, tower_top_z);
        if self.skip_points && self.wall_type != WallType::Cone && outer_points.len() > 1 {
            outer_points.pop();
        }
        let outer_path = self.body_path(&outer_points, z, 1.0);
        self.push_body_path(
            output,
            layer_index,
            outer_path,
            body_tool_index,
            &region_key,
        )?;

        // 4. First-layer brim: outward-offset closed rectangle loops. Smooth
        // timelapse keeps the first-layer brim (only the body infill/perimeter
        // is wall-only), matching canonical `finish_layer_new`.
        if first_tower_layer {
            let loops = self.brim_loops(top_z, layer_height);
            let spacing = self.brim_spacing(layer_height);
            if loops > 0 && spacing > 0.0 {
                for brim_loop in 1..=loops {
                    let offset = spacing * brim_loop as f32;
                    let (bx0, by0) = (x0 - offset, y0 - offset);
                    let (bx1, by1) = (x1 + offset, y1 + offset);
                    let points = [(bx0, by0), (bx1, by0), (bx1, by1), (bx0, by1), (bx0, by0)];
                    let path = self.body_path(&points, z, 1.0);
                    self.push_body_path(output, layer_index, path, 0, &region_key)?;
                }
            }
        }

        Ok(())
    }
}

// ── SDK authoring-path adoption (TASK-111 / packet-17) ─────────────────
//
// `from_config` delegates to the existing `from_config` constructor.
// `run_finalization` uses `insert_entity_at` to position purge paths
// immediately after each tool change's anchor entity.
#[slicer_module]
impl FinalizationModule for WipeTower {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        Self::from_config(config)
    }

    /// Consumes the bed polygon parsed at construction (`self.printable_area`,
    /// see `WipeTower::from_config`) — the key is never re-read here; the
    /// polygon is consumed once per whole print per the `printable_area`
    /// `denied_scopes` comment in `modules/core-modules/wipe-tower/wipe-tower.toml`.
    fn run_finalization(
        &self,
        layers: &[LayerCollectionView],
        output: &mut FinalizationOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if !self.enabled || (self.belt_floor.is_some() && self.belt_purge_tower_enabled) {
            return Ok(());
        }

        let tool_count = self.print_tool_count(layers);
        if self.wipe_tower_filament > 0 && self.wipe_tower_filament > i64::from(tool_count) {
            return Err(ModuleError::fatal(
                7,
                format!(
                    "wipe_tower_filament = {} is out of range for this {}-tool print (valid range 1..={})",
                    self.wipe_tower_filament, tool_count, tool_count
                ),
            ));
        }
        let forced_tool = if self.wipe_tower_filament > 0 {
            Some((self.wipe_tower_filament - 1) as u32)
        } else {
            None
        };

        let plan = self.plan_tower_depths(layers)?;
        let top_z = layers.last().map(|layer| layer.z()).unwrap_or(0.0);
        // `tower_top_z` (DIV-2): max z over the layers that receive tower body
        // entities, used as the cone/rib taper reference height.
        let tower_top_z = plan
            .body_layers
            .iter()
            .filter_map(|&idx| layers.get(idx).map(|layer| layer.z()))
            .fold(f32::NEG_INFINITY, f32::max);
        let tower_top_z = if tower_top_z.is_finite() {
            tower_top_z
        } else {
            0.0
        };

        // Canonical `Print::get_extruder_shared_printable_polygon`: on a
        // multi-extruder print where every extruder declares a usable polygon
        // (`>= 3` vertices), every tower corner must lie inside every extruder's
        // polygon (equivalent to the intersection polygon).
        let shared_extruder_areas: Option<Vec<(u32, Vec<(f32, f32)>)>> =
            if slicer_sdk::host::extruder_count() >= 2 {
                let mut collected = Vec::new();
                let mut complete = true;
                for extruder in 0..slicer_sdk::host::extruder_count() {
                    match self
                        .extruder_printable_areas
                        .get(&extruder)
                        .filter(|polygon| polygon.len() >= 3)
                    {
                        Some(polygon) => collected.push((extruder, polygon.clone())),
                        None => {
                            complete = false;
                            break;
                        }
                    }
                }
                complete.then_some(collected)
            } else {
                None
            };

        // Validate the tower footprint against `printable_area` and
        // `bed_exclude_area`: the brim-expanded bounding rectangle legs and the
        // placed wall-loop vertices across all tower layers (so cone arcs,
        // rib arm tips, and rotated wall corners are checked).
        if !plan.body_layers.is_empty() || plan.max_depth > 0.0 {
            let first_idx = plan.body_layers.first().copied().unwrap_or(0);
            let first_layer_height = plan
                .layer_heights
                .get(first_idx)
                .copied()
                .unwrap_or(DEFAULT_LAYER_HEIGHT);
            let brim_extent = if plan.smooth {
                0.0
            } else {
                self.brim_extent(top_z, first_layer_height)
            };
            let corners = [
                (self.tower_x - brim_extent, self.tower_y - brim_extent),
                (
                    self.tower_x + self.tower_width + brim_extent,
                    self.tower_y - brim_extent,
                ),
                (
                    self.tower_x + self.tower_width + brim_extent,
                    self.tower_y + plan.max_depth + brim_extent,
                ),
                (
                    self.tower_x - brim_extent,
                    self.tower_y + plan.max_depth + brim_extent,
                ),
            ];
            let check_point = |cx: f32, cy: f32| -> Result<(), ModuleError> {
                if !point_in_polygon(cx, cy, &self.printable_area) {
                    return Err(ModuleError::fatal(
                        3,
                        format!(
                            "wipe_tower corner ({cx:.3}, {cy:.3}) lies outside printable_area bed polygon"
                        ),
                    ));
                }
                if let Some(areas) = &shared_extruder_areas {
                    for (extruder, polygon) in areas {
                        if !point_in_polygon(cx, cy, polygon) {
                            return Err(ModuleError::fatal(
                                3,
                                format!(
                                    "wipe_tower corner ({cx:.3}, {cy:.3}) lies outside extruder_printable_area bed polygon for extruder {extruder}"
                                ),
                            ));
                        }
                    }
                }
                if !self.bed_exclude_area.is_empty()
                    && point_in_polygon(cx, cy, &self.bed_exclude_area)
                {
                    return Err(ModuleError::fatal(
                        3,
                        format!(
                            "wipe_tower corner ({cx:.3}, {cy:.3}) lies inside bed_exclude_area"
                        ),
                    ));
                }
                Ok(())
            };
            let check_walls = || -> Result<(), ModuleError> {
                let indices: Vec<usize> = if plan.body_layers.is_empty() {
                    vec![first_idx]
                } else {
                    plan.body_layers.clone()
                };
                for idx in indices {
                    let z = layers.get(idx).map(|layer| layer.z()).unwrap_or(0.0);
                    let layer_depth = plan
                        .layer_depths
                        .get(idx)
                        .copied()
                        .unwrap_or(plan.max_depth);
                    for (wx, wy) in self.wall_loop(z, layer_depth, tower_top_z) {
                        let (cx, cy) = self.place((wx, wy));
                        check_point(cx, cy)?;
                    }
                }
                Ok(())
            };
            if self.rotation_angle != 0.0 {
                check_walls()?;
                for (ox, oy) in corners {
                    let (cx, cy) = self.place((ox, oy));
                    check_point(cx, cy)?;
                }
            } else {
                for (ox, oy) in corners {
                    let (cx, cy) = self.place((ox, oy));
                    check_point(cx, cy)?;
                }
                check_walls()?;
            }
        }

        let first_body_layer = plan.body_layers.first().copied();
        let mut last_tool = 0_u32;

        // Canonical `WipeTower::set_nozzle_last_layer_id`: per-extruder last
        // layer index carrying a tool change involving that extruder.
        let mut last_layer_id: BTreeMap<u32, u32> = BTreeMap::new();
        for view in layers {
            let layer_id = view.layer_index();
            for tc in view.tool_changes() {
                let old_extruder = slicer_sdk::host::extruder_for_tool(tc.from_tool).unwrap_or(0);
                let new_extruder = slicer_sdk::host::extruder_for_tool(tc.to_tool).unwrap_or(0);
                last_layer_id.insert(old_extruder, layer_id);
                last_layer_id.insert(new_extruder, layer_id);
            }
        }

        for (idx, view) in layers.iter().enumerate() {
            let z = view.z();
            let layer_index = view.layer_index();
            let layer_height = plan
                .layer_heights
                .get(idx)
                .copied()
                .unwrap_or(DEFAULT_LAYER_HEIGHT);

            // Snapshot tool_changes BEFORE any insertions to avoid index-remap
            // confusion. Compute tiling block indices in ascending
            // `after_entity_index` order, then insert in REVERSE order (highest
            // after_entity_index first) so insertions at higher indices do not
            // shift lower indices.
            let auto_tool = view
                .tool_changes()
                .iter()
                .max_by_key(|tc| tc.after_entity_index)
                .map(|tc| tc.to_tool)
                .unwrap_or(last_tool);
            if !view.tool_changes().is_empty() {
                let mut changes: Vec<slicer_ir::ToolChange> = view
                    .tool_changes()
                    .iter()
                    .filter(|tc| {
                        self.is_valid_last_layer(tc.to_tool, layer_index, z, &last_layer_id)
                    })
                    .cloned()
                    .collect();
                changes.sort_by_key(|tc| tc.after_entity_index);
                // Accumulate each block's Y start in ascending
                // `after_entity_index` order so blocks of unequal depth still
                // tile disjointly; the old `k * block_depth` slot formula
                // overlapped whenever volumes differed.
                let mut block_starts = Vec::with_capacity(changes.len());
                let mut cursor = 0.0_f32;
                for tc in &changes {
                    let absorbed = self.wiping_volume_for(
                        view.ordered_entities(),
                        tc.after_entity_index,
                        tc.to_tool,
                        layer_height,
                    );
                    let effective_purge =
                        self.effective_purge_volume(tc.from_tool, tc.to_tool, absorbed);
                    block_starts.push((cursor, effective_purge));
                    cursor += self.ramming_depth_for(tc.from_tool, layer_height)
                        + self.block_depth_for(layer_height, effective_purge);
                }
                let mut work: Vec<(usize, slicer_ir::ToolChange)> =
                    changes.into_iter().enumerate().collect();
                work.sort_by_key(|(_, tc)| std::cmp::Reverse(tc.after_entity_index));

                for (block_index, tc) in work {
                    let (block_start_depth, effective_purge) = block_starts[block_index];
                    let pairs = self.generate_purge_paths_in_block(
                        z,
                        layer_height,
                        layer_index,
                        &tc,
                        effective_purge,
                        block_start_depth,
                    );
                    let base_position = tc.after_entity_index + 1;
                    for (offset, (path, region_key)) in pairs.into_iter().enumerate() {
                        let position = base_position + offset as u32;
                        let tool_index = tc.to_tool;
                        output
                            .insert_entity_at(layer_index, position, path, tool_index, region_key)
                            .map_err(|e| ModuleError::fatal(4, e))?;
                    }
                }
            }

            if plan.emit_body.get(idx).copied().unwrap_or(false) {
                let body_tool = forced_tool.unwrap_or(auto_tool);
                if self.is_valid_last_layer(body_tool, layer_index, z, &last_layer_id) {
                    self.emit_finish_layer(
                        output,
                        layer_index,
                        z,
                        plan.layer_depths[idx],
                        layer_height,
                        Some(idx) == first_body_layer,
                        plan.smooth,
                        body_tool,
                        top_z,
                        tower_top_z,
                    )?;
                }
            }

            if !view.tool_changes().is_empty() {
                last_tool = auto_tool;
            }
        }

        Ok(())
    }
}

// ── Opt-in property tests (H-WIPE-TOWER) ─────────────────────────────────────
//
// Two separately stacked gates: the literal visitor's `cfg_test_module` only
// recognizes a bare `#[cfg(test)]`, and `collect_enforced_files`
// (`xtask/src/check_literals.rs`) never collects
// `modules/core-modules/*/src`. The literal and test-quality reviews for this
// out-of-line file are manual (see its module docs), not scanner evidence.

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;

/// Approximate extruded volume (mm³) of a single [`ExtrusionPath3D`] at
/// `layer_height`: planar length × width × layer height, scaled by the
/// segment's flow factor (the same formula the emitter's `mm3_per_mm` uses).
fn entity_volume(path: &ExtrusionPath3D, layer_height: f32) -> f32 {
    if layer_height <= 0.0 || path.points.len() < 2 {
        return 0.0;
    }
    let mut vol = 0.0_f32;
    for pair in path.points.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if b.flow_factor <= 0.0 {
            continue;
        }
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = (dx * dx + dy * dy).sqrt();
        let w = 0.5 * (a.width + b.width);
        vol += len * w * layer_height * b.flow_factor;
    }
    vol
}

// ── Unit tests (packet-58 TDD scaffolding) ───────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ConfigValue, ConfigView, ToolChange};
    use slicer_sdk::traits::{FinalizationOutputBuilder, LayerCollectionView};
    use std::collections::HashMap;

    /// Build a minimal ConfigView with the given key-value pairs.
    fn config_from_pairs(pairs: &[(&str, ConfigValue)]) -> ConfigView {
        let mut map = HashMap::new();
        for (k, v) in pairs {
            map.insert(k.to_string(), v.clone());
        }
        ConfigView::from_map(map)
    }

    /// Build a ConfigView with basic wipe-tower defaults.
    fn default_config() -> ConfigView {
        config_from_pairs(&[
            ("enable_prime_tower", ConfigValue::Bool(true)),
            ("wipe_tower_x", ConfigValue::Float(10.0)),
            ("wipe_tower_y", ConfigValue::Float(10.0)),
            ("prime_tower_width", ConfigValue::Float(60.0)),
            ("prime_volume", ConfigValue::Float(70.0)),
            ("line_width", ConfigValue::Float(0.4)),
            ("retract_length", ConfigValue::Float(2.0)),
            (
                "printable_area",
                ConfigValue::List(vec![
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(250.0),
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(250.0),
                    ConfigValue::Float(250.0),
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(250.0),
                ]),
            ),
        ])
    }

    /// Build a minimal single-layer LayerCollectionIR with one ToolChange.
    fn layer_with_tool_change(after_entity_index: u32) -> slicer_ir::LayerCollectionIR {
        use slicer_ir::{ExtrusionPath3D, ExtrusionRole, Point3WithWidth, PrintEntity, RegionKey};
        slicer_ir::LayerCollectionIR {
            global_layer_index: 0,
            z: 0.2,
            ordered_entities: vec![PrintEntity {
                entity_id: 1,
                path: ExtrusionPath3D {
                    points: vec![
                        Point3WithWidth {
                            x: 5.0,
                            y: 5.0,
                            z: 0.2,
                            width: 0.4,
                            flow_factor: 1.0,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        },
                        Point3WithWidth {
                            x: 6.0,
                            y: 5.0,
                            z: 0.2,
                            width: 0.4,
                            flow_factor: 1.0,
                            overhang_quartile: None,
                            dist_to_top_mm: 0.0,
                            overhang_distance_mm: None,
                        },
                    ],
                    role: ExtrusionRole::OuterWall,
                    speed_factor: 1.0,
                    tool_index: None,
                    order_lock: None,
                },
                role: ExtrusionRole::OuterWall,
                tool_index: 0,
                region_key: RegionKey {
                    global_layer_index: 0,
                    object_id: "cube".to_string(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                topo_order: 0,
            }],
            tool_changes: vec![ToolChange {
                after_entity_index,
                from_tool: 0,
                to_tool: 1,
            }],
            ..Default::default()
        }
    }

    /// AC4 — wipe-tower emits entities tagged `ExtrusionRole::WipeTower`.
    ///
    /// Expected behaviour:
    ///   Given a wipe-tower enabled config and a layer with one ToolChange,
    ///   the module's generate_purge_paths returns at least one entity with
    ///   ExtrusionRole::WipeTower. This verifies that when the gcode emitter
    ///   sees a WipeTower entity it will emit `;TYPE:Prime tower`
    ///   (verified separately in `crates/slicer-gcode/src/emit.rs` unit tests).
    #[test]
    fn emits_prime_tower_role_marker() {
        let config = default_config();
        let tower =
            WipeTower::from_config(&config).expect("from_config must succeed with valid config");

        let tc = ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        };

        // generate_purge_paths returns (ExtrusionPath3D, RegionKey) pairs.
        let pairs = tower.generate_purge_paths(0.2, 0.2, 0, &tc, tower.purge_volume());

        assert!(
            !pairs.is_empty(),
            "AC4 FAIL: generate_purge_paths returned no entities"
        );

        // Every emitted entity must be tagged WipeTower.
        for (i, (path, _rk)) in pairs.iter().enumerate() {
            assert!(
                matches!(path.role, ExtrusionRole::WipeTower),
                "AC4 FAIL: entity {} has role {:?}, expected WipeTower",
                i,
                path.role
            );
        }

        // 17 pairs: one travel, one default-on ramming zigzag (packet 03
        // `enable_filament_ramming` canonical default true), plus 15 scan rows
        // — rows = trunc(70 / cs) + 1 with cs = 0.4 * 0.2 * 60 in f32
        // (70 / cs = 14.583333). The pre-fix burst (travel + 36 rows + the
        // second volume source) yielded 38. (The retract is synthesized
        // host-side by the gcode emitter; the module no longer emits a marker
        // retract entity — packet-58 Fix G.)
        assert_eq!(
            pairs.len(),
            17,
            "AC4 FAIL: expected 17 pairs (travel + ramming zigzag + 15 scan rows), got {}",
            pairs.len()
        );
    }

    #[test]
    fn point_in_polygon_counts_printable_area_edges_as_inside() {
        let square = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert!(point_in_polygon(0.0, 5.0, &square));
        assert!(point_in_polygon(5.0, 0.0, &square));
        assert!(point_in_polygon(5.0, 5.0, &square));
        assert!(!point_in_polygon(-0.001, 5.0, &square));
    }

    /// NC4 — tower placed outside config-supplied bed returns a fatal ModuleError
    /// naming the violating coordinate. Setup: printable_area=[0,0, 100,0, 100,100, 0,100]
    /// (100×100 mm), wipe_tower_x=150.0, wipe_tower_y=150.0 (outside bed).
    #[test]
    fn tower_outside_bed_returns_fatal() {
        let config = config_from_pairs(&[
            ("enable_prime_tower", ConfigValue::Bool(true)),
            ("wipe_tower_x", ConfigValue::Float(150.0)),
            ("wipe_tower_y", ConfigValue::Float(150.0)),
            ("prime_tower_width", ConfigValue::Float(60.0)),
            ("prime_volume", ConfigValue::Float(70.0)),
            ("line_width", ConfigValue::Float(0.4)),
            ("retract_length", ConfigValue::Float(2.0)),
            (
                "printable_area",
                ConfigValue::List(vec![
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(100.0),
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(100.0),
                    ConfigValue::Float(100.0),
                    ConfigValue::Float(0.0),
                    ConfigValue::Float(100.0),
                ]),
            ),
        ]);

        let tower =
            WipeTower::from_config(&config).expect("from_config must succeed with valid config");

        let ir_layer = layer_with_tool_change(0);
        let sdk_layers = vec![LayerCollectionView::new(ir_layer)];
        let mut output = FinalizationOutputBuilder::new();

        let result = tower.run_finalization(&sdk_layers, &mut output, &config);

        assert!(
            result.is_err(),
            "NC4 FAIL: expected run_finalization to return Err for tower outside bed, got Ok"
        );
        let err = result.unwrap_err();
        // The error message must name the violating corner: the default 3.0 mm
        // first-layer brim expands the footprint by 8 loops * 0.35708 mm =
        // 2.8566 mm, so the left/top corner sits at 150 - 2.8566 = 147.143.
        assert!(
            err.message.contains("147.143") && err.message.contains("printable_area"),
            "NC4 FAIL: error message must name the brim-expanded violating corner \
             (147.143) and printable_area. Got: {}",
            err.message
        );
        assert!(
            err.fatal,
            "NC4 FAIL: expected fatal error, got non-fatal: {}",
            err.message
        );
    }

    // ── Ticket 30 (P23 — Multimaterial / Flush options): per-pair purge volume ──
    //
    // `flush_volumes_matrix` / `flush_multiplier` replace the flat `prime_volume`
    // with canonical's per-filament-pair volume
    // (`WipeTower2::extract_wipe_volumes` -> `plan_toolchange`). The observable
    // behaviour here is the depth of the purge box: the scan-line row count
    // scales with the selected volume.

    /// Config identical to `default_config` plus a 2x2 flush matrix and an
    /// explicit multiplier. `[0][1]` = 480 mm^3, so at multiplier 0.5 the
    /// 0 -> 1 change purges 240 mm^3 against `prime_volume`'s 70 mm^3.
    fn config_with_flush_matrix(multiplier: f64, matrix: &[f64]) -> ConfigView {
        let mut pairs: Vec<(&str, ConfigValue)> = vec![
            ("enable_prime_tower", ConfigValue::Bool(true)),
            ("wipe_tower_x", ConfigValue::Float(10.0)),
            ("wipe_tower_y", ConfigValue::Float(10.0)),
            ("prime_tower_width", ConfigValue::Float(60.0)),
            ("prime_volume", ConfigValue::Float(70.0)),
            ("line_width", ConfigValue::Float(0.4)),
            ("retract_length", ConfigValue::Float(2.0)),
            ("flush_multiplier", ConfigValue::Float(multiplier)),
        ];
        let matrix_value =
            ConfigValue::List(matrix.iter().map(|v| ConfigValue::Float(*v)).collect());
        pairs.push(("flush_volumes_matrix", matrix_value));
        pairs.push((
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
            ]),
        ));
        config_from_pairs(&pairs)
    }

    /// Number of scan-line entities in a purge burst: two-point positive-flow
    /// WipeTower rows. The leading travel is flow 0.0 and the packet-03
    /// ramming zigzag is a four-point path, so neither counts; the interface
    /// lead-in and ironing passes are off in these fixtures.
    fn scan_line_count(pairs: &[(ExtrusionPath3D, RegionKey)]) -> usize {
        pairs
            .iter()
            .filter(|(path, _)| {
                matches!(path.role, ExtrusionRole::WipeTower)
                    && path.points.len() == 2
                    && path.points.iter().all(|p| p.flow_factor > 0.0)
            })
            .count()
    }

    fn tool_change(from_tool: u32, to_tool: u32) -> slicer_ir::ToolChange {
        slicer_ir::ToolChange {
            after_entity_index: 0,
            from_tool,
            to_tool,
        }
    }

    /// With no matrix configured, every pair purges the flat `prime_volume` —
    /// the pre-ticket-30 behaviour, unchanged.
    #[test]
    fn absent_flush_matrix_falls_back_to_prime_volume() {
        let tower = WipeTower::from_config(&default_config()).expect("valid config");
        assert_eq!(tower.purge_volume_for(0, 1), 70.0);
        assert_eq!(tower.purge_volume_for(1, 0), 70.0);
    }

    /// A configured matrix selects per-pair volumes, scaled by the multiplier.
    #[test]
    fn flush_matrix_selects_per_pair_volume() {
        let tower =
            WipeTower::from_config(&config_with_flush_matrix(0.5, &[0.0, 480.0, 120.0, 0.0]))
                .expect("valid config");

        assert_eq!(tower.purge_volume_for(0, 1), 240.0);
        assert_eq!(tower.purge_volume_for(1, 0), 60.0);
        assert_eq!(tower.purge_volume_for(0, 0), 0.0);
    }

    /// `flush_multiplier` is the only thing that changes between these two
    /// towers, and it changes the emitted geometry.
    #[test]
    fn flush_multiplier_scales_emitted_purge_geometry() {
        let matrix = [0.0, 480.0, 480.0, 0.0];
        let low =
            WipeTower::from_config(&config_with_flush_matrix(0.5, &matrix)).expect("valid config");
        let high =
            WipeTower::from_config(&config_with_flush_matrix(1.0, &matrix)).expect("valid config");

        let tc = tool_change(0, 1);
        let low_lines = scan_line_count(&low.generate_purge_paths(
            0.2,
            0.2,
            0,
            &tc,
            low.purge_volume_for(tc.from_tool, tc.to_tool),
        ));
        let high_lines = scan_line_count(&high.generate_purge_paths(
            0.2,
            0.2,
            0,
            &tc,
            high.purge_volume_for(tc.from_tool, tc.to_tool),
        ));

        // Row form (packet 04): cross_section = line_width * layer_height *
        // tower_width is mm^3 per full-width row, so the volume quotient is a
        // row count and the burst emits `trunc(volume / cross_section) + 1`
        // rows (canonical `WipeTower2::get_wipe_depth`'s `int(...) + 1`).
        // Measured in f32 at this fixture: 240 / cs = 49.999996 and
        // 480 / cs = 99.99999 — both land just below an integer and truncate
        // down, so the +1 gives 50 and 100 rows. The pre-fix millimetre walk
        // emitted 125 rows for 240 mm^3, which this pin rejects.
        let cross_section = 0.4f32 * 0.2f32 * 60.0f32;
        let expected = |volume: f32| ((volume / cross_section).trunc() + 1.0) as usize;
        assert_eq!(
            low_lines,
            expected(240.0),
            "multiplier 0.5 -> 240 mm^3 -> 50 rows"
        );
        assert_eq!(
            high_lines,
            expected(480.0),
            "multiplier 1.0 -> 480 mm^3 -> 100 rows"
        );
        assert!(
            high_lines > low_lines,
            "raising flush_multiplier must deepen the purge box: {} vs {}",
            high_lines,
            low_lines
        );
    }

    /// The matrix changes geometry against the `prime_volume` baseline — the
    /// non-default-value behaviour assertion the map's authoring rule 1 requires.
    #[test]
    fn flush_matrix_changes_emitted_purge_geometry_against_prime_volume() {
        let baseline = WipeTower::from_config(&default_config()).expect("valid config");
        let matrixed =
            WipeTower::from_config(&config_with_flush_matrix(1.0, &[0.0, 480.0, 480.0, 0.0]))
                .expect("valid config");

        let tc = tool_change(0, 1);
        let baseline_lines = scan_line_count(&baseline.generate_purge_paths(
            0.2,
            0.2,
            0,
            &tc,
            baseline.purge_volume_for(tc.from_tool, tc.to_tool),
        ));
        let matrixed_lines = scan_line_count(&matrixed.generate_purge_paths(
            0.2,
            0.2,
            0,
            &tc,
            matrixed.purge_volume_for(tc.from_tool, tc.to_tool),
        ));

        assert!(
            matrixed_lines > baseline_lines,
            "480 mm^3 from the matrix must out-purge prime_volume's 70 mm^3: {} vs {}",
            matrixed_lines,
            baseline_lines
        );
    }

    /// A tool index outside the matrix falls back rather than panicking — the
    /// matrix is sized for the profile's tool count, which need not match the
    /// tool indices a given print actually uses.
    #[test]
    fn tool_index_outside_matrix_falls_back_to_prime_volume() {
        let tower =
            WipeTower::from_config(&config_with_flush_matrix(1.0, &[0.0, 480.0, 480.0, 0.0]))
                .expect("valid config");
        assert_eq!(tower.purge_volume_for(0, 5), 70.0);
        assert_eq!(tower.purge_volume_for(5, 0), 70.0);
    }

    /// A non-square matrix mis-indexes every pair, so it is rejected at
    /// construction instead of silently truncated.
    #[test]
    fn non_square_flush_matrix_returns_fatal() {
        let err = match WipeTower::from_config(&config_with_flush_matrix(1.0, &[0.0, 480.0, 480.0]))
        {
            Ok(_) => panic!("non-square flush_volumes_matrix must be rejected"),
            Err(e) => e,
        };
        assert!(
            err.message.contains("flush_volumes_matrix"),
            "error must name the offending key, got: {}",
            err.message
        );
    }

    /// The canonical default multiplier applies when the profile supplies none.
    /// The manifest default of a plain float key never reaches a module, so this
    /// pins the in-code fallback.
    #[test]
    fn flush_multiplier_defaults_to_canonical_value() {
        let tower = WipeTower::from_config(&default_config()).expect("valid config");
        assert_eq!(tower.flush_multiplier(), DEFAULT_FLUSH_MULTIPLIER);
        assert_eq!(tower.flush_multiplier(), 0.3);
    }

    // ── Ticket 40 (P33 — Extruder / Nozzle / MMU Hardware): grab_length ──
    //
    // `grab_length` reduces the purge volume of a tool change by the volume of
    // the filament the extruder extrudes for detection during the change
    // (canonical `GCode.cpp` toolchange path:
    // `wipe_volume = std::max(0.f, wipe_volume - grab_length * 2.4)`). The
    // reduction lands in `purge_volume_for`, so the purge box's scan-line row
    // count shrinks with it.

    /// `default_config` plus a `grab_length` value.
    fn config_with_grab_length(grab: f64) -> ConfigView {
        config_with_grab_and_prime(grab, 70.0)
    }

    /// `default_config` plus `grab_length` and an explicit `prime_volume`.
    fn config_with_grab_and_prime(grab: f64, prime: f64) -> ConfigView {
        let mut pairs: Vec<(&str, ConfigValue)> = vec![
            ("enable_prime_tower", ConfigValue::Bool(true)),
            ("wipe_tower_x", ConfigValue::Float(10.0)),
            ("wipe_tower_y", ConfigValue::Float(10.0)),
            ("prime_tower_width", ConfigValue::Float(60.0)),
            ("prime_volume", ConfigValue::Float(prime)),
            ("line_width", ConfigValue::Float(0.4)),
            ("retract_length", ConfigValue::Float(2.0)),
            ("grab_length", ConfigValue::Float(grab)),
        ];
        pairs.push((
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
            ]),
        ));
        config_from_pairs(&pairs)
    }

    /// `config_with_flush_matrix` plus a `grab_length` value.
    fn config_with_flush_matrix_and_grab(multiplier: f64, matrix: &[f64], grab: f64) -> ConfigView {
        let mut pairs: Vec<(&str, ConfigValue)> = vec![
            ("enable_prime_tower", ConfigValue::Bool(true)),
            ("wipe_tower_x", ConfigValue::Float(10.0)),
            ("wipe_tower_y", ConfigValue::Float(10.0)),
            ("prime_tower_width", ConfigValue::Float(60.0)),
            ("prime_volume", ConfigValue::Float(70.0)),
            ("line_width", ConfigValue::Float(0.4)),
            ("retract_length", ConfigValue::Float(2.0)),
            ("flush_multiplier", ConfigValue::Float(multiplier)),
            ("grab_length", ConfigValue::Float(grab)),
        ];
        let matrix_value =
            ConfigValue::List(matrix.iter().map(|v| ConfigValue::Float(*v)).collect());
        pairs.push(("flush_volumes_matrix", matrix_value));
        pairs.push((
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
            ]),
        ));
        config_from_pairs(&pairs)
    }

    /// Absent `grab_length` (the canonical default 0) is identity — the
    /// pre-ticket-40 behaviour, unchanged.
    #[test]
    fn grab_length_absent_is_identity() {
        let tower = WipeTower::from_config(&default_config()).expect("valid config");
        assert_eq!(tower.grab_length(), 0.0);
        assert_eq!(tower.purge_volume_for(0, 1), 70.0);
        assert_eq!(tower.purge_volume_for(1, 0), 70.0);
    }

    /// A non-default `grab_length` reduces the purge volume by
    /// `grab_length * 2.4` (the 1.75 mm filament cross-section both canonical
    /// read sites hardcode), on the `prime_volume` fallback and the matrix
    /// path alike.
    #[test]
    fn grab_length_reduces_purge_volume() {
        let tower = WipeTower::from_config(&config_with_grab_length(5.0)).expect("valid config");
        assert_eq!(tower.grab_length(), 5.0);
        // 70 - 5 * 2.4 = 70 - 12 = 58.
        assert_eq!(tower.purge_volume_for(0, 1), 58.0);
        assert_eq!(tower.purge_volume_for(1, 0), 58.0);

        let matrixed = WipeTower::from_config(&config_with_flush_matrix_and_grab(
            0.5,
            &[0.0, 480.0, 120.0, 0.0],
            5.0,
        ))
        .expect("valid config");
        // Matrix path: 240 - 12 = 228 (grab applies after the multiplier).
        assert_eq!(matrixed.purge_volume_for(0, 1), 228.0);
        assert_eq!(matrixed.purge_volume_for(1, 0), 48.0);
    }

    /// The reduction clamps at zero — a grab volume larger than the purge
    /// volume yields an empty purge, matching canonical's `std::max(0.f, ...)`.
    #[test]
    fn grab_length_clamps_purge_volume_at_zero() {
        let tower = WipeTower::from_config(&config_with_grab_length(100.0)).expect("valid config");
        assert_eq!(tower.purge_volume_for(0, 1), 0.0);
        assert_eq!(tower.purge_volume_for(1, 0), 0.0);
    }

    /// `grab_length` is the only thing that changes between these two towers,
    /// and it changes the emitted geometry: the purge box's scan-line row
    /// count shrinks with it.
    #[test]
    fn grab_length_reduces_emitted_purge_geometry() {
        let baseline = WipeTower::from_config(&default_config()).expect("valid config");
        let grabbed = WipeTower::from_config(&config_with_grab_length(5.0)).expect("valid config");

        let tc = tool_change(0, 1);
        let baseline_pairs = baseline.generate_purge_paths(
            0.2,
            0.2,
            0,
            &tc,
            baseline.purge_volume_for(tc.from_tool, tc.to_tool),
        );
        let grabbed_pairs = grabbed.generate_purge_paths(
            0.2,
            0.2,
            0,
            &tc,
            grabbed.purge_volume_for(tc.from_tool, tc.to_tool),
        );

        // Row form (packet 04): cs = line_width * layer_height * tower_width is
        // mm^3 per full-width row, so the burst emits trunc(volume / cs) + 1
        // rows. default_config's 70 mm^3 -> trunc(14.583333) + 1 = 15 rows;
        // grab_length 5.0 removes 5 * 2.4 = 12 mm^3, leaving 58 mm^3 ->
        // trunc(12.083333) + 1 = 13 rows (both quotients far from an integer,
        // so the f32 ulp in cs cannot move them).
        let baseline_lines = scan_line_count(&baseline_pairs);
        let grabbed_lines = scan_line_count(&grabbed_pairs);
        assert_eq!(baseline_lines, 15, "default 70 mm^3 -> 15 scan rows");
        assert_eq!(grabbed_lines, 13, "grab 5.0 -> 58 mm^3 -> 13 scan rows");
        assert!(
            grabbed_lines < baseline_lines,
            "grab_length must shallow the purge box: {} vs {}",
            grabbed_lines,
            baseline_lines
        );
    }
}
