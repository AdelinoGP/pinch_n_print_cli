#![allow(missing_docs)]

//! Visual Debugger v2 — pure-Rust, dependency-free, deterministic shaded
//! rendering of final G-code (Track A).
//!
//! Three render families share one model/palette pipeline:
//!
//! - `shaded_beads`: top-down 2.5D capsules with cylindrical lighting and
//!   flow-derived bead widths.
//! - `cross-section-xz` / `cross-section-yz`: vertical slab slices drawn as
//!   shaded rounded cross-sections.
//! - `isometric_3d`: orthographic software renderer with a floating-point
//!   Z-buffer and elliptical 3D capsules.
//!
//! Everything here is additive: the legacy `pnp_cli visual-debug --request`
//! bundle path in `visual_debug.rs` is untouched and remains the
//! schema-versioned entry point for model/pipeline taps.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_4, PI};
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use png::{BitDepth, ColorType, Encoder};
use serde_json::{json, Value};

use crate::visual_debug::visual_debug_gcode::{parse_gcode, Segment};
use slicer_runtime::visual_debug_style::{fnv1a, tool_palette_color};
use slicer_runtime::{Projector, ViewportBoundsMm};

#[path = "visual_debug_v2_compare.rs"]
pub mod compare;

// ─────────────────────────────── constants ────────────────────────────────

/// Dark slate canvas background (`#1e222a`).
pub const BACKGROUND: [u8; 3] = [0x1e, 0x22, 0x2a];
/// Fallback filament diameter when the file states none.
pub const DEFAULT_FILAMENT_DIAMETER_MM: f64 = 1.75;
/// Fallback line width used only when ΔE or layer height is unusable.
pub const DEFAULT_LINE_WIDTH_MM: f64 = 0.4;
/// Lower clamp for flow-derived bead width (mm).
pub const MIN_BEAD_WIDTH_MM: f64 = 0.08;
/// Upper clamp for flow-derived bead width (mm).
pub const MAX_BEAD_WIDTH_MM: f64 = 4.0;
/// Fallback layer height used for vertical geometry when the file has no
/// `;Z:` / `;HEIGHT:` / `--layer-height` information at all.
pub const DEFAULT_FALLBACK_HEIGHT_MM: f64 = 0.2;
/// Speed heatmap domain (mm/s). Fixed so PnP and OrcaSlicer are comparable.
pub const SPEED_MIN_MM_S: f64 = 0.0;
/// Speed heatmap domain upper bound (mm/s).
pub const SPEED_MAX_MM_S: f64 = 300.0;
/// Width heatmap domain lower bound (mm).
pub const WIDTH_MIN_MM: f64 = 0.0;
/// Width heatmap domain upper bound (mm).
pub const WIDTH_MAX_MM: f64 = 1.5;

// Canonical OrcaSlicer-familiar semantic role colors on the dark canvas.
const COLOR_OUTER_WALL: [u8; 3] = [255, 128, 0];
const COLOR_INNER_WALL: [u8; 3] = [255, 204, 0];
const COLOR_TOP_SOLID: [u8; 3] = [238, 64, 64];
const COLOR_BOTTOM_SOLID: [u8; 3] = [190, 36, 68];
const COLOR_INTERNAL_SOLID: [u8; 3] = [160, 82, 220];
const COLOR_SPARSE_INFILL: [u8; 3] = [150, 44, 44];
const COLOR_GAP_FILL: [u8; 3] = [224, 250, 255];
const COLOR_IRONING: [u8; 3] = [244, 166, 121];
const COLOR_SUPPORT: [u8; 3] = [0, 176, 96];
const COLOR_SUPPORT_INTERFACE: [u8; 3] = [0, 190, 170];
const COLOR_BRIM_SKIRT: [u8; 3] = [64, 144, 255];
const COLOR_BRIDGE: [u8; 3] = [64, 110, 255];
const COLOR_OVERHANG: [u8; 3] = [96, 136, 255];
const COLOR_UNCLASSIFIED: [u8; 3] = [136, 142, 152];

/// Deterministic custom-role palette; indexed by FNV-1a hash of the role
/// string. Used for `Custom` and any unrecognized role label.
pub const CUSTOM_ROLE_PALETTE: [[u8; 3]; 12] = [
    [255, 99, 132],
    [54, 162, 235],
    [255, 206, 86],
    [75, 192, 192],
    [153, 102, 255],
    [255, 159, 64],
    [0, 200, 120],
    [232, 90, 220],
    [180, 220, 60],
    [80, 180, 255],
    [255, 110, 110],
    [120, 230, 180],
];

// ─────────────────────────────── options ──────────────────────────────────

/// How geometry should be colored in the v2 view modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum V2ColorBy {
    #[default]
    Role,
    Speed,
    Width,
    Tool,
}

impl V2ColorBy {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "role" => Ok(Self::Role),
            "speed" => Ok(Self::Speed),
            "width" => Ok(Self::Width),
            "tool" => Ok(Self::Tool),
            other => Err(format!(
                "invalid --color-by '{other}': expected role, speed, width, or tool"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::Speed => "speed",
            Self::Width => "width",
            Self::Tool => "tool",
        }
    }
}

/// Rendered view family selected by `--view`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderViewKind {
    ShadedBeads,
    Isometric3d,
    CrossSectionXz,
    CrossSectionYz,
}

impl RenderViewKind {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "shaded-beads" | "shaded" => Ok(Self::ShadedBeads),
            "isometric-3d" | "isometric" | "iso" => Ok(Self::Isometric3d),
            "cross-section-xz" | "cross-section" | "xz" => Ok(Self::CrossSectionXz),
            "cross-section-yz" | "yz" => Ok(Self::CrossSectionYz),
            other => Err(format!(
                "invalid --view '{other}': expected shaded_beads, isometric_3d, \
                 cross-section-xz, or cross-section-yz"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ShadedBeads => "shaded_beads",
            Self::Isometric3d => "isometric_3d",
            Self::CrossSectionXz => "cross-section-xz",
            Self::CrossSectionYz => "cross-section-yz",
        }
    }
}

/// Named camera preset for the `isometric_3d` software renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraPreset {
    #[default]
    IsoNe,
    IsoNw,
    Front,
    Side,
}

impl CameraPreset {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "iso-ne" | "isone" => Ok(Self::IsoNe),
            "iso-nw" | "isonw" => Ok(Self::IsoNw),
            "front" => Ok(Self::Front),
            "side" => Ok(Self::Side),
            other => Err(format!(
                "invalid --camera '{other}': expected iso-ne, iso-nw, front, or side"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::IsoNe => "iso-ne",
            Self::IsoNw => "iso-nw",
            Self::Front => "front",
            Self::Side => "side",
        }
    }

    /// `(azimuth_deg, elevation_deg)` from the approved v2 spec.
    pub fn azimuth_elevation_deg(self) -> (f64, f64) {
        match self {
            Self::IsoNe => (45.0, 35.264_389_682_491),
            Self::IsoNw => (135.0, 35.264_389_682_491),
            Self::Front => (0.0, 10.0),
            Self::Side => (90.0, 10.0),
        }
    }
}

// ─────────────────────────────── palette ──────────────────────────────────

/// Canonical semantic role classification for rendering and stats.
///
/// Known OrcaSlicer/PnP `;TYPE:` labels map to one stable display name so
/// stats can pair PnP and Orca output even when spacing or synonyms differ.
pub fn canonical_role_name(role: &str) -> String {
    let lower = role.trim().to_ascii_lowercase();
    let collapsed = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.as_str() {
        "" => "Unclassified".to_string(),
        "unclassified" => "Unclassified".to_string(),
        "outer wall" | "external perimeter" | "external wall" => "Outer wall".to_string(),
        "inner wall" | "internal perimeter" | "internal wall" | "perimeter" => {
            "Inner wall".to_string()
        }
        "top surface" | "top solid infill" | "top" => "Top surface".to_string(),
        "bottom surface" | "bottom solid infill" | "bottom" => "Bottom surface".to_string(),
        "internal solid infill" | "internal solid" | "solid infill" => {
            "Internal solid infill".to_string()
        }
        "sparse infill" | "infill" => "Sparse infill".to_string(),
        "gap fill" | "gap infill" | "gapfill" => "Gap fill".to_string(),
        "ironing" | "ironing infill" => "Ironing".to_string(),
        "support" | "support material" => "Support".to_string(),
        "support interface" => "Support interface".to_string(),
        "support base interface" => "Support base interface".to_string(),
        "support transition" => "Support transition".to_string(),
        "brim" => "Brim".to_string(),
        "skirt" => "Skirt".to_string(),
        "brim/skirt" => "Brim".to_string(),
        "bridge" => "Bridge".to_string(),
        "internal bridge" => "Internal bridge".to_string(),
        "overhang wall" => "Overhang wall".to_string(),
        "custom" => "Custom".to_string(),
        _ => role.trim().to_string(),
    }
}

/// OrcaSlicer-familiar semantic role color on the dark canvas. Unknown and
/// custom roles hash deterministically through FNV-1a into
/// [`CUSTOM_ROLE_PALETTE`].
pub fn role_color(role: &str) -> [u8; 3] {
    let canonical = canonical_role_name(role);
    match canonical.as_str() {
        "Outer wall" => COLOR_OUTER_WALL,
        "Inner wall" => COLOR_INNER_WALL,
        "Top surface" => COLOR_TOP_SOLID,
        "Bottom surface" => COLOR_BOTTOM_SOLID,
        "Internal solid infill" => COLOR_INTERNAL_SOLID,
        "Sparse infill" => COLOR_SPARSE_INFILL,
        "Gap fill" => COLOR_GAP_FILL,
        "Ironing" => COLOR_IRONING,
        "Support" | "Support base interface" | "Support transition" => COLOR_SUPPORT,
        "Support interface" => COLOR_SUPPORT_INTERFACE,
        "Brim" | "Skirt" => COLOR_BRIM_SKIRT,
        "Bridge" | "Internal bridge" => COLOR_BRIDGE,
        "Overhang wall" => COLOR_OVERHANG,
        "Unclassified" => COLOR_UNCLASSIFIED,
        _ => custom_role_color(role),
    }
}

/// FNV-1a palette entry for a custom / unrecognized role string.
pub fn custom_role_color(role: &str) -> [u8; 3] {
    CUSTOM_ROLE_PALETTE[(fnv1a(role.as_bytes()) as usize) % CUSTOM_ROLE_PALETTE.len()]
}

/// Blue → cyan → green → yellow → red perceptual heatmap ramp.
pub fn heatmap_ramp(t: f64) -> [u8; 3] {
    const STOPS: [[u8; 3]; 5] = [
        [24, 48, 224],
        [0, 196, 244],
        [40, 212, 96],
        [250, 222, 40],
        [238, 48, 36],
    ];
    ramp_lookup(&STOPS, t)
}

/// Purple → magenta → orange → yellow width heatmap ramp (distinct from the
/// speed ramp so the two palettes cannot be confused side by side).
pub fn width_ramp(t: f64) -> [u8; 3] {
    const STOPS: [[u8; 3]; 5] = [
        [58, 32, 130],
        [124, 48, 180],
        [205, 74, 130],
        [245, 140, 60],
        [255, 232, 120],
    ];
    ramp_lookup(&STOPS, t)
}

fn ramp_lookup(stops: &[[u8; 3]], t: f64) -> [u8; 3] {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scaled = t * (stops.len() - 1) as f64;
    let idx = (scaled.floor() as usize).min(stops.len() - 2);
    let frac = scaled - idx as f64;
    let a = stops[idx];
    let b = stops[idx + 1];
    [
        (f64::from(a[0]) + (f64::from(b[0]) - f64::from(a[0])) * frac).round() as u8,
        (f64::from(a[1]) + (f64::from(b[1]) - f64::from(a[1])) * frac).round() as u8,
        (f64::from(a[2]) + (f64::from(b[2]) - f64::from(a[2])) * frac).round() as u8,
    ]
}

/// Feedrate in mm/s → heatmap color (fixed 0..300 mm/s domain).
pub fn speed_color(feedrate_mm_s: f64) -> [u8; 3] {
    let t = (feedrate_mm_s - SPEED_MIN_MM_S) / (SPEED_MAX_MM_S - SPEED_MIN_MM_S);
    heatmap_ramp(t)
}

/// Bead width in mm → width heatmap color (fixed 0..1.5 mm domain).
pub fn width_color(width_mm: f64) -> [u8; 3] {
    let t = (width_mm - WIDTH_MIN_MM) / (WIDTH_MAX_MM - WIDTH_MIN_MM);
    width_ramp(t)
}

// ───────────────────────────── ΔE-derived width ───────────────────────────

/// Derive a bead width in mm from extrusion flow.
///
/// `A = ΔE · π(d/2)² / L`; `w = A/h + h·(1 − π/4)`, clamped to
/// `[0.08, 4.0]` mm. Falls back to `fallback_line_width_mm` (also clamped)
/// when `ΔE <= 0`, `L <= 0`, `h <= 0`, or the filament diameter is unusable.
pub fn bead_width_mm(
    e_delta_mm: f64,
    length_mm: f64,
    layer_height_mm: f64,
    filament_diameter_mm: f64,
    fallback_line_width_mm: f64,
) -> f64 {
    let fallback = if fallback_line_width_mm.is_finite() {
        fallback_line_width_mm.clamp(MIN_BEAD_WIDTH_MM, MAX_BEAD_WIDTH_MM)
    } else {
        DEFAULT_LINE_WIDTH_MM
    };
    if !(e_delta_mm > 0.0)
        || !(length_mm > 0.0)
        || !(layer_height_mm > 0.0)
        || !(filament_diameter_mm > 0.0)
        || !filament_diameter_mm.is_finite()
    {
        return fallback;
    }
    let filament_area = PI * (filament_diameter_mm / 2.0).powi(2);
    let area = e_delta_mm * filament_area / length_mm;
    let width = area / layer_height_mm + layer_height_mm * (1.0 - FRAC_PI_4);
    if !width.is_finite() {
        return fallback;
    }
    width.clamp(MIN_BEAD_WIDTH_MM, MAX_BEAD_WIDTH_MM)
}

// ──────────────────────────────── bounds ──────────────────────────────────

/// Axis-aligned world-space XY bounds in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl Bounds {
    pub fn from_min_max(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Self {
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    pub fn from_points(a: [f64; 2], b: [f64; 2]) -> Self {
        Self {
            min_x: a[0].min(b[0]),
            min_y: a[1].min(b[1]),
            max_x: a[0].max(b[0]),
            max_y: a[1].max(b[1]),
        }
    }

    pub fn include_point(&mut self, x: f64, y: f64) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    pub fn centroid(self) -> [f64; 2] {
        [
            (self.min_x + self.max_x) * 0.5,
            (self.min_y + self.max_y) * 0.5,
        ]
    }

    pub fn width(self) -> f64 {
        self.max_x - self.min_x
    }

    pub fn height(self) -> f64 {
        self.max_y - self.min_y
    }

    /// Grow by a fixed margin (mm) on every side.
    pub fn with_margin_mm(self, margin: f64) -> Self {
        Self {
            min_x: self.min_x - margin,
            min_y: self.min_y - margin,
            max_x: self.max_x + margin,
            max_y: self.max_y + margin,
        }
    }

    /// Convert to the shared `ViewportBoundsMm` with the standard fixed 2 mm
    /// margin used by top-down visual-debug framing.
    pub fn to_viewport_with_margin(self) -> ViewportBoundsMm {
        ViewportBoundsMm {
            min_x: self.min_x as f32,
            min_y: self.min_y as f32,
            max_x: self.max_x as f32,
            max_y: self.max_y as f32,
        }
        .with_margin()
    }

    pub fn shift(self, dx: f64, dy: f64) -> Self {
        Self {
            min_x: self.min_x + dx,
            min_y: self.min_y + dy,
            max_x: self.max_x + dx,
            max_y: self.max_y + dy,
        }
    }
}

fn padded_viewport(h_min: f64, h_max: f64, v_min: f64, v_max: f64, frac: f64) -> ViewportBoundsMm {
    let h_span = (h_max - h_min).max(1e-3);
    let v_span = (v_max - v_min).max(1e-3);
    let margin = (h_span.max(v_span) * frac).max(0.05);
    ViewportBoundsMm {
        min_x: (h_min - margin) as f32,
        min_y: (v_min - margin) as f32,
        max_x: (h_max + margin) as f32,
        max_y: (v_max + margin) as f32,
    }
}

// ──────────────────────────────── model ───────────────────────────────────

/// Options controlling how a [`V2Model`] is derived from parsed G-code.
#[derive(Debug, Clone)]
pub struct ModelBuildOptions {
    pub layer_height_override_mm: Option<f64>,
    pub line_width_fallback_mm: f64,
}

impl Default for ModelBuildOptions {
    fn default() -> Self {
        Self {
            layer_height_override_mm: None,
            line_width_fallback_mm: DEFAULT_LINE_WIDTH_MM,
        }
    }
}

impl ModelBuildOptions {
    fn fallback_line_width(&self) -> f64 {
        if self.line_width_fallback_mm > 0.0 && self.line_width_fallback_mm.is_finite() {
            self.line_width_fallback_mm
        } else {
            DEFAULT_LINE_WIDTH_MM
        }
    }
}

/// One motion segment with its resolved width/height/feedrate metadata.
#[derive(Debug, Clone)]
pub struct BeadSegment {
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub is_extrusion: bool,
    pub role: String,
    pub tool: u32,
    pub e_delta_mm: f64,
    pub feedrate_mm_s: Option<f64>,
    pub width_mm: f64,
    pub height_mm: f64,
    pub length_mm: f64,
}

/// One parsed layer with resolved Z/height and its motion segments.
#[derive(Debug, Clone)]
pub struct V2Layer {
    pub index: i64,
    /// The `;Z:` marker value when the file carried one (used for nearest-Z
    /// layer alignment).
    pub z_marker_mm: Option<f64>,
    /// Effective top-of-layer Z used for rendering (marker, or a derived
    /// stack position for files without markers).
    pub z_mm: f64,
    /// Resolved layer height in mm. `0.0` means "unknown" (width derivation
    /// then falls back to the line-width fallback).
    pub height_mm: f64,
    pub segments: Vec<BeadSegment>,
}

/// Complete parsed model used by all v2 renderers and compare.
#[derive(Debug, Clone)]
pub struct V2Model {
    pub layers: Vec<V2Layer>,
    pub filament_diameters_mm: Vec<f64>,
    pub warnings: Vec<String>,
    pub bounds_extrusion: Option<Bounds>,
    pub bounds_all: Option<Bounds>,
    pub z_max_mm: f64,
}

/// Scan the raw G-code for per-layer `;HEIGHT:` markers keyed by the
/// parser's raw layer index (incremented on `;LAYER_CHANGE`, starting at -1).
fn parse_layer_height_markers(text: &str) -> BTreeMap<i64, f64> {
    let mut markers = BTreeMap::new();
    let mut layer_index: i64 = -1;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with(";LAYER_CHANGE") {
            layer_index += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix(";HEIGHT:") {
            if let Ok(h) = rest.trim().parse::<f64>() {
                if h.is_finite() && h > 0.0 {
                    markers.insert(layer_index, h);
                }
            }
        }
    }
    markers
}

impl V2Model {
    pub fn build(text: &str, opts: &ModelBuildOptions) -> Self {
        let parsed = parse_gcode(text);
        let height_markers = parse_layer_height_markers(text);
        let diameters = if parsed.filament_diameters_mm.is_empty() {
            vec![DEFAULT_FILAMENT_DIAMETER_MM]
        } else {
            parsed.filament_diameters_mm.clone()
        };
        let fallback_width = opts.fallback_line_width();

        // Layer indices are normally 0,1,2,... from `;LAYER_CHANGE`. A file
        // without any `;LAYER_CHANGE` puts everything in the parser's
        // negative pre-layer bucket; map that lone bucket to layer 0.
        let has_non_negative = parsed.layers.iter().any(|l| l.layer_index >= 0);
        let mut parsed_layers: Vec<_> = parsed
            .layers
            .into_iter()
            .filter(|l| (has_non_negative && l.layer_index >= 0) || !has_non_negative)
            .collect();
        parsed_layers.sort_by_key(|l| l.layer_index);
        if !has_non_negative {
            for layer in &mut parsed_layers {
                layer.layer_index = 0;
            }
        }
        let height_marker_for = |raw_index: i64| -> Option<f64> {
            height_markers
                .get(&raw_index)
                .copied()
                .filter(|h| h.is_finite() && *h > 0.0)
        };

        let mut layers: Vec<V2Layer> = Vec::with_capacity(parsed_layers.len());
        let mut prev_z = 0.0_f64;
        let mut bounds_extrusion: Option<Bounds> = None;
        let mut bounds_all: Option<Bounds> = None;
        let mut z_max = 0.0_f64;

        for layer in parsed_layers {
            let raw_index = if has_non_negative {
                layer.layer_index
            } else {
                -1
            };
            let layer_height_marker = height_marker_for(raw_index);
            let z_marker = layer.layer_z.filter(|z| z.is_finite());
            let stride_hint = layer_height_marker
                .or(opts
                    .layer_height_override_mm
                    .filter(|h| h.is_finite() && *h > 0.0))
                .unwrap_or(DEFAULT_FALLBACK_HEIGHT_MM);
            let z_mm = match z_marker {
                Some(z) => z,
                None => prev_z + stride_hint,
            };
            let z_delta_height = match z_marker {
                Some(z) if z > prev_z => z - prev_z,
                _ => 0.0,
            };
            let height_mm = opts
                .layer_height_override_mm
                .filter(|h| h.is_finite() && *h > 0.0)
                .or(layer_height_marker)
                .unwrap_or(z_delta_height);
            prev_z = z_mm;
            if z_mm.is_finite() {
                z_max = z_max.max(z_mm);
            }

            let mut segments = Vec::with_capacity(layer.segments.len());
            for seg in &layer.segments {
                segments.push(build_bead_segment(
                    seg,
                    layer.layer_index,
                    z_mm,
                    height_mm,
                    &diameters,
                    fallback_width,
                ));
            }

            for seg in &segments {
                if let Some(b) = bounds_all.as_mut() {
                    b.include_point(seg.from[0], seg.from[1]);
                    b.include_point(seg.to[0], seg.to[1]);
                } else {
                    bounds_all = Some(Bounds::from_points(seg.from, seg.to));
                }
                if seg.is_extrusion {
                    if let Some(b) = bounds_extrusion.as_mut() {
                        b.include_point(seg.from[0], seg.from[1]);
                        b.include_point(seg.to[0], seg.to[1]);
                    } else {
                        bounds_extrusion = Some(Bounds::from_points(seg.from, seg.to));
                    }
                }
            }

            layers.push(V2Layer {
                index: layer.layer_index,
                z_marker_mm: z_marker,
                z_mm,
                height_mm,
                segments,
            });
        }

        Self {
            layers,
            filament_diameters_mm: diameters,
            warnings: parsed.warnings,
            bounds_extrusion,
            bounds_all,
            z_max_mm: z_max,
        }
    }

    pub fn layer_position(&self, layer_index: i64) -> Option<usize> {
        self.layers.iter().position(|l| l.index == layer_index)
    }

    pub fn effective_bounds(&self, extrusion_only: bool) -> Bounds {
        let chosen = if extrusion_only {
            self.bounds_extrusion.or(self.bounds_all)
        } else {
            self.bounds_all.or(self.bounds_extrusion)
        };
        chosen.unwrap_or_else(|| Bounds::from_min_max(0.0, 0.0, 1.0, 1.0))
    }

    /// Total extruded filament length (mm of filament) per canonical role.
    pub fn role_stats(&self) -> BTreeMap<String, RoleTotals> {
        let mut stats: BTreeMap<String, RoleTotals> = BTreeMap::new();
        for layer in &self.layers {
            for seg in &layer.segments {
                if !seg.is_extrusion {
                    continue;
                }
                let role = canonical_role_name(&seg.role);
                let entry = stats.entry(role).or_default();
                entry.move_count += 1;
                entry.filament_length_mm += seg.e_delta_mm.max(0.0);
                let d = self.filament_diameter_for(seg.tool);
                entry.volume_mm3 += seg.e_delta_mm.max(0.0) * PI * (d / 2.0).powi(2);
            }
        }
        stats
    }

    pub fn filament_diameter_for(&self, tool: u32) -> f64 {
        filament_diameter_for(&self.filament_diameters_mm, tool)
    }
}

/// Per-role aggregate totals.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoleTotals {
    pub move_count: u64,
    pub filament_length_mm: f64,
    pub volume_mm3: f64,
}

fn filament_diameter_for(diameters: &[f64], tool: u32) -> f64 {
    if diameters.is_empty() {
        return DEFAULT_FILAMENT_DIAMETER_MM;
    }
    let idx = (tool as usize).min(diameters.len() - 1);
    let d = diameters[idx];
    if d.is_finite() && d > 0.0 {
        d
    } else {
        DEFAULT_FILAMENT_DIAMETER_MM
    }
}

fn build_bead_segment(
    seg: &Segment,
    _layer_index: i64,
    _layer_z: f64,
    layer_height_mm: f64,
    diameters: &[f64],
    fallback_line_width_mm: f64,
) -> BeadSegment {
    let from = [seg.from.x, seg.from.y];
    let to = [seg.to.x, seg.to.y];
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length_mm = (dx * dx + dy * dy).sqrt();
    let feedrate_mm_s = seg
        .feedrate_mm_min
        .filter(|f| f.is_finite() && *f > 0.0)
        .map(|f| f / 60.0);
    let width_mm = if seg.is_extrusion {
        let d = filament_diameter_for(diameters, seg.tool);
        bead_width_mm(
            seg.e_delta_mm,
            length_mm,
            layer_height_mm,
            d,
            fallback_line_width_mm,
        )
    } else {
        0.0
    };
    BeadSegment {
        from,
        to,
        is_extrusion: seg.is_extrusion,
        role: seg.role.clone(),
        tool: seg.tool,
        e_delta_mm: seg.e_delta_mm,
        feedrate_mm_s,
        width_mm,
        height_mm: layer_height_mm,
        length_mm,
    }
}

// ─────────────────────────── shared canvas helpers ────────────────────────

pub(crate) fn background_buffer(width: u32, height: u32) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for _ in 0..(width as usize * height as usize) {
        rgb.extend_from_slice(&BACKGROUND);
    }
    rgb
}

pub(crate) fn set_pixel(rgb: &mut [u8], width: u32, height: u32, x: i64, y: i64, color: [u8; 3]) {
    if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
        return;
    }
    let idx = (y as u32 * width + x as u32) as usize * 3;
    rgb[idx] = color[0];
    rgb[idx + 1] = color[1];
    rgb[idx + 2] = color[2];
}

pub(crate) fn blend_pixel(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    x: i64,
    y: i64,
    color: [u8; 3],
    alpha: f64,
) {
    if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let idx = (y as u32 * width + x as u32) as usize * 3;
    for c in 0..3 {
        let dst = f64::from(rgb[idx + c]);
        let src = f64::from(color[c]);
        rgb[idx + c] = (dst + (src - dst) * a).round().clamp(0.0, 255.0) as u8;
    }
}

pub(crate) fn fill_rect(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    color: [u8; 3],
    alpha: f64,
) {
    let xa = x0.min(x1).max(0);
    let xb = x0.max(x1).min(i64::from(width) - 1);
    let ya = y0.min(y1).max(0);
    let yb = y0.max(y1).min(i64::from(height) - 1);
    if xa > xb || ya > yb {
        return;
    }
    if alpha >= 0.999 {
        for y in ya..=yb {
            for x in xa..=xb {
                set_pixel(rgb, width, height, x, y, color);
            }
        }
    } else {
        for y in ya..=yb {
            for x in xa..=xb {
                blend_pixel(rgb, width, height, x, y, color, alpha);
            }
        }
    }
}

pub(crate) fn draw_line(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    p0: (f64, f64),
    p1: (f64, f64),
    color: [u8; 3],
    alpha: f64,
) {
    let mut x0 = p0.0.round() as i64;
    let mut y0 = p0.1.round() as i64;
    let x1 = p1.0.round() as i64;
    let y1 = p1.1.round() as i64;
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx: i64 = if x0 < x1 { 1 } else { -1 };
    let sy: i64 = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        if alpha >= 0.999 {
            set_pixel(rgb, width, height, x0, y0, color);
        } else {
            blend_pixel(rgb, width, height, x0, y0, color, alpha);
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

// ─────────────────────────── bitmap 5x7 font ──────────────────────────────

/// 5×7 bitmap glyph rows for `ch` (uppercase; bit 4 is the leftmost column).
pub(crate) fn glyph_rows(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        ',' => [0, 0, 0, 0, 0b00100, 0b00100, 0b01000],
        ':' => [0, 0b00100, 0b00100, 0, 0b00100, 0b00100, 0],
        ';' => [0, 0b00100, 0b00100, 0, 0b00100, 0b00100, 0b01000],
        '-' => [0, 0, 0, 0b01110, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0b11111],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        '\\' => [
            0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001,
        ],
        '%' => [
            0b11001, 0b11010, 0b00100, 0b00100, 0b01000, 0b01011, 0b10011,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '[' => [
            0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110,
        ],
        ']' => [
            0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110,
        ],
        '+' => [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0],
        '=' => [0, 0, 0b11111, 0, 0b11111, 0, 0],
        '<' => [
            0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010,
        ],
        '>' => [
            0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000,
        ],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0, 0b00100],
        '|' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        '*' => [0, 0b00100, 0b10101, 0b01110, 0b10101, 0b00100, 0],
        '\'' => [0b00100, 0b00100, 0b01000, 0, 0, 0, 0],
        '"' => [0b01010, 0b01010, 0, 0, 0, 0, 0],
        '~' => [0, 0, 0b01000, 0b10101, 0b00010, 0, 0],
        _ => [0, 0, 0, 0, 0, 0, 0],
    }
}

pub(crate) fn text_width_px(text: &str, scale: u32) -> u32 {
    let chars = text.chars().count() as u32;
    if chars == 0 {
        0
    } else {
        (chars * 6 - 1) * scale
    }
}

pub(crate) fn draw_text(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    x: i64,
    y: i64,
    scale: u32,
    color: [u8; 3],
    text: &str,
) {
    let s = scale.max(1) as i64;
    let mut cx = x;
    for ch in text.chars() {
        let rows = glyph_rows(ch);
        for (row_idx, bits) in rows.iter().enumerate() {
            for col in 0..5_i64 {
                if bits & (1 << (4 - col)) != 0 {
                    for sy in 0..s {
                        for sx in 0..s {
                            set_pixel(
                                rgb,
                                width,
                                height,
                                cx + col * s + sx,
                                y + row_idx as i64 * s + sy,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cx += 6 * s;
    }
}

// ──────────────────────────── render params ───────────────────────────────

/// Render toggles shared by the v2 view modes (and by compare panels).
#[derive(Debug, Clone, Copy)]
pub struct RenderParams {
    pub color_by: V2ColorBy,
    pub show_travels: bool,
    pub ghost_prev_layer: bool,
}

impl Default for RenderParams {
    fn default() -> Self {
        Self {
            color_by: V2ColorBy::Role,
            show_travels: false,
            ghost_prev_layer: false,
        }
    }
}

/// A rendered RGB buffer plus a binary extrusion-coverage mask (same pixel
/// layout, 1 = extrusion bead coverage; travel/ghost/legend excluded).
#[derive(Debug, Clone)]
pub struct RenderedBuffer {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub mask: Vec<u8>,
}

/// Layer selection filter for rendering.
#[derive(Debug, Clone, Default)]
pub struct LayerFilter {
    pub only: Option<BTreeSet<i64>>,
    pub max_index: Option<i64>,
}

impl LayerFilter {
    pub fn includes(&self, index: i64) -> bool {
        self.only.as_ref().is_none_or(|set| set.contains(&index))
            && self.max_index.is_none_or(|max| index <= max)
    }

    pub fn up_to(index: i64) -> Self {
        Self {
            only: None,
            max_index: Some(index),
        }
    }
}

pub fn segment_color(seg: &BeadSegment, color_by: V2ColorBy) -> [u8; 3] {
    match color_by {
        V2ColorBy::Role => role_color(&seg.role),
        V2ColorBy::Speed => speed_color(seg.feedrate_mm_s.unwrap_or(SPEED_MIN_MM_S)),
        V2ColorBy::Width => width_color(seg.width_mm),
        V2ColorBy::Tool => tool_palette_color(seg.tool),
    }
}

fn ghost_color(base: [u8; 3]) -> [u8; 3] {
    let lum = 0.299 * f64::from(base[0]) + 0.587 * f64::from(base[1]) + 0.114 * f64::from(base[2]);
    [
        (0.30 * f64::from(base[0]) + 0.70 * lum * 0.72 + 22.0).clamp(0.0, 255.0) as u8,
        (0.30 * f64::from(base[1]) + 0.70 * lum * 0.80 + 28.0).clamp(0.0, 255.0) as u8,
        (0.30 * f64::from(base[2]) + 0.70 * lum * 0.92 + 36.0).clamp(0.0, 255.0) as u8,
    ]
}

fn normalize3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// ────────────────────────── legend bar drawing ────────────────────────────

pub(crate) fn draw_legend(rgb: &mut [u8], width: u32, height: u32, color_by: V2ColorBy) {
    let (title, min_label, max_label, ramp): (&str, &str, &str, fn(f64) -> [u8; 3]) = match color_by
    {
        V2ColorBy::Speed => ("SPEED MM/S", "0", "300", heatmap_ramp),
        V2ColorBy::Width => ("BEAD WIDTH MM", "0.0", "1.5", width_ramp),
        V2ColorBy::Role | V2ColorBy::Tool => return,
    };
    let scale: u32 = if height >= 700 { 2 } else { 1 };
    let s = scale as i64;
    let bar_w = (180 * s).min(i64::from(width) / 3).max(40);
    let bar_h = 10 * s;
    let pad = 12 * s;
    let x0 = pad;
    let y_bar = i64::from(height) - pad - bar_h - 14 * s;
    let y_title = y_bar - 9 * s - 8;
    let panel_x0 = pad - 6;
    let panel_y0 = y_title - 6;
    let panel_x1 = x0 + bar_w + 6;
    let panel_y1 = i64::from(height) - pad + 4;
    fill_rect(
        rgb,
        width,
        height,
        panel_x0,
        panel_y0,
        panel_x1,
        panel_y1,
        [12, 14, 18],
        0.72,
    );
    draw_text(
        rgb,
        width,
        height,
        x0,
        y_title,
        scale,
        [226, 232, 240],
        title,
    );
    for dx in 0..bar_w {
        let t = if bar_w <= 1 {
            0.0
        } else {
            dx as f64 / (bar_w - 1) as f64
        };
        let color = ramp(t);
        for dy in 0..bar_h {
            set_pixel(rgb, width, height, x0 + dx, y_bar + dy, color);
        }
    }
    for dx in 0..bar_w {
        set_pixel(rgb, width, height, x0 + dx, y_bar - 1, [220, 226, 234]);
        set_pixel(rgb, width, height, x0 + dx, y_bar + bar_h, [220, 226, 234]);
    }
    draw_text(
        rgb,
        width,
        height,
        x0,
        y_bar + bar_h + 4 * s,
        scale,
        [220, 226, 234],
        min_label,
    );
    let max_w = i64::from(text_width_px(max_label, scale));
    draw_text(
        rgb,
        width,
        height,
        x0 + bar_w - max_w,
        y_bar + bar_h + 4 * s,
        scale,
        [220, 226, 234],
        max_label,
    );
}

/// Legend metadata for render summaries.
pub fn legend_summary(color_by: V2ColorBy) -> Option<Value> {
    match color_by {
        V2ColorBy::Speed => Some(json!({
            "title": "speed_mm_s",
            "min": SPEED_MIN_MM_S,
            "max": SPEED_MAX_MM_S,
            "ramp": "blue-cyan-green-yellow-red"
        })),
        V2ColorBy::Width => Some(json!({
            "title": "bead_width_mm",
            "min": WIDTH_MIN_MM,
            "max": WIDTH_MAX_MM,
            "ramp": "purple-magenta-orange-yellow"
        })),
        V2ColorBy::Role | V2ColorBy::Tool => None,
    }
}

// ─────────────────────── 2D shaded bead rasterizer ────────────────────────

const CAPSULE_LIGHT: [f64; 3] = [-0.45, -0.55, 0.70];
const CAPSULE_HALF: [f64; 3] = [-0.45, -0.55, 1.70];

fn shade_capsule_color(
    base: [u8; 3],
    l: [f64; 3],
    h: [f64; 3],
    nx: f64,
    ny: f64,
    rho: f64,
    z: f64,
) -> [u8; 3] {
    let ndotl = (nx * rho * l[0] + ny * rho * l[1] + z * l[2]).max(0.0);
    let ndoth = (nx * rho * h[0] + ny * rho * h[1] + z * h[2]).max(0.0);
    let diffuse = 0.36 + 0.64 * ndotl;
    let spec = ndoth.powi(22) * 0.55;
    let mut out = [0u8; 3];
    for c in 0..3 {
        let v = f64::from(base[c]) * diffuse + 255.0 * spec;
        out[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Rasterize one shaded 2D capsule (rounded bead) into `rgb` (and optionally
/// into the coverage mask). `p0`/`p1` are pixel coordinates, `radius_px` is
/// the bead half-width in pixels.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_capsule_2d(
    rgb: &mut [u8],
    mut mask: Option<&mut [u8]>,
    width: u32,
    height: u32,
    p0: (f64, f64),
    p1: (f64, f64),
    radius_px: f64,
    base: [u8; 3],
    alpha: f64,
    ghost: bool,
) {
    let r = radius_px.max(0.35);
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len2 = dx * dx + dy * dy;
    let pad = r + 1.5;
    let x_min = ((p0.0.min(p1.0) - pad).floor() as i64).max(0);
    let x_max = ((p0.0.max(p1.0) + pad).ceil() as i64).min(i64::from(width) - 1);
    let y_min = ((p0.1.min(p1.1) - pad).floor() as i64).max(0);
    let y_max = ((p0.1.max(p1.1) + pad).ceil() as i64).min(i64::from(height) - 1);
    if x_min > x_max || y_min > y_max {
        return;
    }
    let shaded_base = if ghost { ghost_color(base) } else { base };
    let light = normalize3(CAPSULE_LIGHT);
    let half = normalize3(CAPSULE_HALF);
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            let px = x as f64 + 0.5;
            let py = y as f64 + 0.5;
            let t = if len2 > 1e-12 {
                (((px - p0.0) * dx + (py - p0.1) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cx = p0.0 + t * dx;
            let cy = p0.1 + t * dy;
            let ox = px - cx;
            let oy = py - cy;
            let dist = (ox * ox + oy * oy).sqrt();
            let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = (y as u32 * width + x as u32) as usize;
            if cov >= 0.5 {
                if let Some(m) = mask.as_deref_mut() {
                    m[idx] = 1;
                }
            }
            let (nx, ny) = if dist > 1e-9 {
                (ox / dist, oy / dist)
            } else {
                (0.0, 0.0)
            };
            let rho = (dist / r).min(1.0);
            let z = (1.0 - rho * rho).max(0.0).sqrt();
            let color = shade_capsule_color(shaded_base, light, half, nx, ny, rho, z);
            let a = alpha * cov;
            if a >= 0.999 {
                set_pixel(rgb, width, height, x, y, color);
            } else {
                blend_pixel(rgb, width, height, x, y, color, a);
            }
        }
    }
}

/// Render one layer of `shaded_beads` at pixel size `width` x `height`
/// through the caller-supplied world viewport (already margined).
#[allow(clippy::too_many_arguments)]
pub fn render_shaded_beads_layer(
    model: &V2Model,
    layer_pos: usize,
    viewport: ViewportBoundsMm,
    width: u32,
    height: u32,
    params: &RenderParams,
    xy_shift: [f64; 2],
) -> RenderedBuffer {
    let projector = Projector::new(viewport, width, height);
    let mut rgb = background_buffer(width, height);
    let mut mask = vec![0u8; width as usize * height as usize];

    let draw_layer =
        |rgb: &mut [u8], mask: &mut Option<&mut [u8]>, layer: &V2Layer, ghost: bool| {
            let alpha = if ghost { 0.42 } else { 1.0 };
            for seg in &layer.segments {
                if !seg.is_extrusion {
                    continue;
                }
                let p0 = projector.project(seg.from[0] + xy_shift[0], seg.from[1] + xy_shift[1]);
                let p1 = projector.project(seg.to[0] + xy_shift[0], seg.to[1] + xy_shift[1]);
                let radius_px = (seg.width_mm * 0.5 * projector.scale_mm(1.0)).max(0.35);
                let base = segment_color(seg, params.color_by);
                draw_capsule_2d(
                    rgb,
                    mask.as_deref_mut(),
                    width,
                    height,
                    p0,
                    p1,
                    radius_px,
                    base,
                    alpha,
                    ghost,
                );
            }
        };

    if params.ghost_prev_layer && layer_pos > 0 {
        let mut no_mask: Option<&mut [u8]> = None;
        draw_layer(&mut rgb, &mut no_mask, &model.layers[layer_pos - 1], true);
    }
    if let Some(layer) = model.layers.get(layer_pos) {
        let mut mask_ref: Option<&mut [u8]> = Some(&mut mask);
        draw_layer(&mut rgb, &mut mask_ref, layer, false);
        if params.show_travels {
            for seg in &layer.segments {
                if seg.is_extrusion {
                    continue;
                }
                let p0 = projector.project(seg.from[0] + xy_shift[0], seg.from[1] + xy_shift[1]);
                let p1 = projector.project(seg.to[0] + xy_shift[0], seg.to[1] + xy_shift[1]);
                draw_line(&mut rgb, width, height, p0, p1, [112, 196, 224], 0.32);
            }
        }
    }
    draw_legend(&mut rgb, width, height, params.color_by);
    RenderedBuffer {
        width,
        height,
        rgb,
        mask,
    }
}

// ───────────────────────── cross-section renderer ─────────────────────────

/// Which vertical plane a cross-section projects onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossSectionPlane {
    /// `(X, Z)` slice at a constant `Y`.
    Xz,
    /// `(Y, Z)` slice at a constant `X`.
    Yz,
}

impl CrossSectionPlane {
    pub fn name(self) -> &'static str {
        match self {
            Self::Xz => "cross-section-xz",
            Self::Yz => "cross-section-yz",
        }
    }
}

/// Resolved cross-section plane + slab thickness in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossSectionSpec {
    pub plane: CrossSectionPlane,
    pub plane_mm: f64,
    pub slab_thickness_mm: f64,
}

impl CrossSectionSpec {
    /// Resolve `mid` / numeric slice coordinate against a model's XY bounds.
    pub fn resolve(
        plane: CrossSectionPlane,
        slice_arg: Option<&str>,
        bounds: Bounds,
        slab_thickness_mm: f64,
    ) -> Result<Self, String> {
        if !(slab_thickness_mm.is_finite() && slab_thickness_mm > 0.0) {
            return Err(format!(
                "--slab-thickness must be a positive finite number, got {slab_thickness_mm}"
            ));
        }
        let mid = match plane {
            CrossSectionPlane::Xz => (bounds.min_y + bounds.max_y) * 0.5,
            CrossSectionPlane::Yz => (bounds.min_x + bounds.max_x) * 0.5,
        };
        let plane_mm = match slice_arg {
            None => mid,
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.eq_ignore_ascii_case("mid") {
                    mid
                } else {
                    let value: f64 = trimmed.parse().map_err(|_| {
                        format!(
                            "invalid slice coordinate '{trimmed}': expected a number in mm or 'mid'"
                        )
                    })?;
                    if !value.is_finite() {
                        return Err(format!("slice coordinate must be finite, got '{trimmed}'"));
                    }
                    value
                }
            }
        };
        Ok(Self {
            plane,
            plane_mm,
            slab_thickness_mm,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rounded_rect_shaded(
    rgb: &mut [u8],
    mask: &mut [u8],
    width: u32,
    height: u32,
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    radius_px: f64,
    base: [u8; 3],
    alpha: f64,
) {
    let xa = x0.min(x1);
    let xb = x0.max(x1);
    let ya = y0.min(y1);
    let yb = y0.max(y1);
    let hx = ((xb - xa) * 0.5).max(0.5);
    let hy = ((yb - ya) * 0.5).max(0.5);
    let cx = (xa + xb) * 0.5;
    let cy = (ya + yb) * 0.5;
    let rad = radius_px.clamp(0.0, hx.min(hy));
    let bevel = hx.min(hy).max(1.0);
    let px_min = (xa.floor() as i64 - 1).max(0);
    let px_max = (xb.ceil() as i64 + 1).min(i64::from(width) - 1);
    let py_min = (ya.floor() as i64 - 1).max(0);
    let py_max = (yb.ceil() as i64 + 1).min(i64::from(height) - 1);
    if px_min > px_max || py_min > py_max {
        return;
    }
    for py in py_min..=py_max {
        for px in px_min..=px_max {
            let fx = px as f64 + 0.5;
            let fy = py as f64 + 0.5;
            let dx = (fx - cx).abs() - (hx - rad);
            let dy = (fy - cy).abs() - (hy - rad);
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            let inside = dx.max(dy).min(0.0);
            let sdf = outside + inside - rad;
            let cov = (0.5 - sdf).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = (py as u32 * width + px as u32) as usize;
            if cov >= 0.5 {
                mask[idx] = 1;
            }
            let depth = (-sdf / bevel).clamp(0.0, 1.0);
            let z = (1.0 - (1.0 - depth) * (1.0 - depth)).max(0.0).sqrt();
            let gx = ((fx - cx) / hx).clamp(-1.0, 1.0);
            let gy = ((fy - cy) / hy).clamp(-1.0, 1.0);
            let directional = (-0.55 * gx - 0.60 * gy).clamp(-1.0, 1.0) * (1.0 - z * 0.75);
            let shade = (0.36 + 0.64 * z + 0.16 * directional).clamp(0.22, 1.25);
            let spec = z.powi(6) * 0.10;
            let mut color = [0u8; 3];
            for c in 0..3 {
                let v = f64::from(base[c]) * shade + 255.0 * spec;
                color[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            let a = alpha * cov;
            if a >= 0.999 {
                set_pixel(rgb, width, height, px, py, color);
            } else {
                blend_pixel(rgb, width, height, px, py, color, a);
            }
        }
    }
}

/// Render a vertical cross-section (XZ or YZ) of the model.
///
/// `horizontal_bounds` and `z_range` are in the same (possibly XY-shifted)
/// world frame as `spec.plane_mm`; `xy_shift` is applied to segment
/// coordinates only. Layers are filtered by `filter` and drawn in ascending
/// layer order so higher layers overlay lower ones at shared boundaries.
#[allow(clippy::too_many_arguments)]
pub fn render_cross_section(
    model: &V2Model,
    spec: CrossSectionSpec,
    filter: &LayerFilter,
    horizontal_bounds: (f64, f64),
    z_range: (f64, f64),
    width: u32,
    height: u32,
    params: &RenderParams,
    xy_shift: [f64; 2],
) -> RenderedBuffer {
    let viewport = padded_viewport(
        horizontal_bounds.0,
        horizontal_bounds.1,
        z_range.0,
        z_range.1,
        0.04,
    );
    let projector = Projector::new(viewport, width, height);
    let mut rgb = background_buffer(width, height);
    let mut mask = vec![0u8; width as usize * height as usize];
    let slab_half = spec.slab_thickness_mm * 0.5;
    let horizontal_shift = match spec.plane {
        CrossSectionPlane::Xz => xy_shift[0],
        CrossSectionPlane::Yz => xy_shift[1],
    };
    let slice_shift = match spec.plane {
        CrossSectionPlane::Xz => xy_shift[1],
        CrossSectionPlane::Yz => xy_shift[0],
    };

    for layer in &model.layers {
        if !filter.includes(layer.index) {
            continue;
        }
        let layer_h = if layer.height_mm > 0.0 && layer.height_mm.is_finite() {
            layer.height_mm
        } else {
            DEFAULT_FALLBACK_HEIGHT_MM
        };
        let z_top = layer.z_mm;
        let z_bottom = z_top - layer_h;
        for seg in &layer.segments {
            if !seg.is_extrusion {
                continue;
            }
            let (h0, h1, s0, s1) = match spec.plane {
                CrossSectionPlane::Xz => (seg.from[0], seg.to[0], seg.from[1], seg.to[1]),
                CrossSectionPlane::Yz => (seg.from[1], seg.to[1], seg.from[0], seg.to[0]),
            };
            let s0 = s0 + slice_shift;
            let s1 = s1 + slice_shift;
            let (s_lo, s_hi) = if s0 <= s1 { (s0, s1) } else { (s1, s0) };
            if s_hi < spec.plane_mm - slab_half || s_lo > spec.plane_mm + slab_half {
                continue;
            }
            let h0 = h0 + horizontal_shift;
            let h1 = h1 + horizontal_shift;
            let hw = seg.width_mm.max(0.05);
            let x0_mm = h0.min(h1) - hw * 0.5;
            let x1_mm = h0.max(h1) + hw * 0.5;
            let pa = projector.project(x0_mm, z_bottom);
            let pb = projector.project(x1_mm, z_top);
            let x0 = pa.0.min(pb.0);
            let x1 = pa.0.max(pb.0);
            let y0 = pa.1.min(pb.1);
            let y1 = pa.1.max(pb.1);
            let radius_px = (hw.min(layer_h) * 0.5 * projector.scale_mm(1.0))
                .min((x1 - x0) * 0.5)
                .min((y1 - y0) * 0.5);
            let base = segment_color(seg, params.color_by);
            draw_rounded_rect_shaded(
                &mut rgb, &mut mask, width, height, x0, x1, y0, y1, radius_px, base, 1.0,
            );
        }
        if params.show_travels {
            for seg in &layer.segments {
                if seg.is_extrusion {
                    continue;
                }
                let (h0, h1, s0, s1) = match spec.plane {
                    CrossSectionPlane::Xz => (seg.from[0], seg.to[0], seg.from[1], seg.to[1]),
                    CrossSectionPlane::Yz => (seg.from[1], seg.to[1], seg.from[0], seg.to[0]),
                };
                let s0 = s0 + slice_shift;
                let s1 = s1 + slice_shift;
                let (s_lo, s_hi) = if s0 <= s1 { (s0, s1) } else { (s1, s0) };
                if s_hi < spec.plane_mm - slab_half || s_lo > spec.plane_mm + slab_half {
                    continue;
                }
                let z_mid = z_top - layer_h * 0.5;
                let pa = projector.project(h0 + horizontal_shift, z_mid);
                let pb = projector.project(h1 + horizontal_shift, z_mid);
                draw_line(&mut rgb, width, height, pa, pb, [112, 196, 224], 0.30);
            }
        }
    }
    draw_legend(&mut rgb, width, height, params.color_by);
    RenderedBuffer {
        width,
        height,
        rgb,
        mask,
    }
}

// ─────────────────────── isometric 3D software renderer ───────────────────

/// Orthographic camera for the software Z-buffered 3D renderer.
#[derive(Debug, Clone, Copy)]
pub struct IsoCamera {
    right: [f64; 3],
    up: [f64; 3],
    forward: [f64; 3],
    cam_dir: [f64; 3],
    center: [f64; 3],
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    width: u32,
    height: u32,
}

impl IsoCamera {
    /// Build a camera framed to `xy_bounds` and world height `0..=z_max_mm`
    /// (already multiplied by `--z-scale`), fitting the 8 bounding-box
    /// corners into `width` x `height` with a small margin.
    pub fn new(
        preset: CameraPreset,
        xy_bounds: Bounds,
        z_max_mm: f64,
        width: u32,
        height: u32,
    ) -> Self {
        let (az_deg, el_deg) = preset.azimuth_elevation_deg();
        let az = az_deg.to_radians();
        let el = el_deg.to_radians();
        let cam_dir = [el.cos() * az.cos(), el.cos() * az.sin(), el.sin()];
        let forward = [-cam_dir[0], -cam_dir[1], -cam_dir[2]];
        let world_up = [0.0, 0.0, 1.0];
        let right = normalize3(cross3(forward, world_up));
        let up = normalize3(cross3(right, forward));
        let z_top = z_max_mm.max(0.1);
        let center = [
            (xy_bounds.min_x + xy_bounds.max_x) * 0.5,
            (xy_bounds.min_y + xy_bounds.max_y) * 0.5,
            z_top * 0.5,
        ];
        let mut u_min = f64::INFINITY;
        let mut u_max = f64::NEG_INFINITY;
        let mut v_min = f64::INFINITY;
        let mut v_max = f64::NEG_INFINITY;
        for &x in &[xy_bounds.min_x, xy_bounds.max_x] {
            for &y in &[xy_bounds.min_y, xy_bounds.max_y] {
                for &z in &[0.0, z_top] {
                    let rel = [x - center[0], y - center[1], z - center[2]];
                    let u = dot3(rel, right);
                    let v = dot3(rel, up);
                    u_min = u_min.min(u);
                    u_max = u_max.max(u);
                    v_min = v_min.min(v);
                    v_max = v_max.max(v);
                }
            }
        }
        let w = f64::from(width.max(1));
        let h = f64::from(height.max(1));
        let pad_x = (w * 0.06).max(4.0);
        let pad_y = (h * 0.06).max(4.0);
        let span_u = (u_max - u_min).max(1e-6);
        let span_v = (v_max - v_min).max(1e-6);
        let scale = ((w - 2.0 * pad_x) / span_u).min((h - 2.0 * pad_y) / span_v);
        let u_mid = (u_min + u_max) * 0.5;
        let v_mid = (v_min + v_max) * 0.5;
        Self {
            right,
            up,
            forward,
            cam_dir,
            center,
            scale: scale.max(1e-6),
            offset_x: w * 0.5 - u_mid * scale,
            offset_y: h * 0.5 + v_mid * scale,
            width,
            height,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Project a world point to `(screen_x, screen_y, depth)`. Smaller depth
    /// is closer to the camera.
    pub fn project(&self, point: [f64; 3]) -> (f64, f64, f64) {
        let rel = [
            point[0] - self.center[0],
            point[1] - self.center[1],
            point[2] - self.center[2],
        ];
        let u = dot3(rel, self.right);
        let v = dot3(rel, self.up);
        let depth = dot3(rel, self.forward);
        (
            self.offset_x + u * self.scale,
            self.offset_y - v * self.scale,
            depth,
        )
    }
}

const ISO_LIGHT_CAM: [f64; 3] = [-0.45, 0.55, 0.72];
const ISO_HALF_CAM: [f64; 3] = [-0.45, 0.55, 1.72];
const ISO_SSAA: usize = 2;

struct IsoBuffers {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
    zbuf: Vec<f32>,
    mask: Vec<u8>,
}

impl IsoBuffers {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgb: background_buffer(width, height),
            zbuf: vec![f32::INFINITY; width as usize * height as usize],
            mask: vec![0u8; width as usize * height as usize],
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_capsule_3d(
    buf: &mut IsoBuffers,
    camera: &IsoCamera,
    p0: [f64; 3],
    p1: [f64; 3],
    rw: f64,
    rh: f64,
    base: [u8; 3],
    alpha: f64,
    height_factor: f64,
) {
    let axis = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if len < 1e-9 || rw <= 0.0 || rh <= 0.0 {
        return;
    }
    let t_axis = [axis[0] / len, axis[1] / len, axis[2] / len];
    let s_raw = cross3([0.0, 0.0, 1.0], t_axis);
    let s_len = (s_raw[0] * s_raw[0] + s_raw[1] * s_raw[1] + s_raw[2] * s_raw[2]).sqrt();
    if s_len < 1e-9 {
        return;
    }
    let s_axis = [s_raw[0] / s_len, s_raw[1] / s_len, s_raw[2] / s_len];
    let u_axis = normalize3(cross3(t_axis, s_axis));
    let rcap = rw.max(0.01);

    // Project the 8 extreme cross-section corners at both endpoints to build
    // a conservative screen-space bounding box.
    let mut min_px = f64::INFINITY;
    let mut max_px = f64::NEG_INFINITY;
    let mut min_py = f64::INFINITY;
    let mut max_py = f64::NEG_INFINITY;
    for &p in &[p0, p1] {
        for &ss in &[-1.0, 1.0] {
            for &us in &[-1.0, 1.0] {
                for &ts in &[-1.0, 1.0] {
                    let q = [
                        p[0] + ss * rw * s_axis[0] + us * rh * u_axis[0] + ts * rcap * t_axis[0],
                        p[1] + ss * rw * s_axis[1] + us * rh * u_axis[1] + ts * rcap * t_axis[1],
                        p[2] + ss * rw * s_axis[2] + us * rh * u_axis[2] + ts * rcap * t_axis[2],
                    ];
                    let (sx, sy, _) = camera.project(q);
                    min_px = min_px.min(sx);
                    max_px = max_px.max(sx);
                    min_py = min_py.min(sy);
                    max_py = max_py.max(sy);
                }
            }
        }
    }
    let x0 = (min_px.floor() as i64 - 1).max(0);
    let x1 = (max_px.ceil() as i64 + 1).min(i64::from(buf.width) - 1);
    let y0 = (min_py.floor() as i64 - 1).max(0);
    let y1 = (max_py.ceil() as i64 + 1).min(i64::from(buf.height) - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    let cam_dir = camera.cam_dir;
    let right = camera.right;
    let up = camera.up;
    let as_s = dot3(cam_dir, s_axis);
    let au = dot3(cam_dir, u_axis);
    let at = dot3(cam_dir, t_axis);
    let inv_rw2 = 1.0 / (rw * rw);
    let inv_rh2 = 1.0 / (rh * rh);
    let inv_cap2 = 1.0 / (rcap * rcap);
    let qa = as_s * as_s * inv_rw2 + au * au * inv_rh2;
    if qa < 1e-14 {
        return;
    }
    let light = normalize3(ISO_LIGHT_CAM);
    let half = normalize3(ISO_HALF_CAM);

    for py in y0..=y1 {
        for px in x0..=x1 {
            let fx = px as f64 + 0.5;
            let fy = py as f64 + 0.5;
            let u_pix = (fx - camera.offset_x) / camera.scale;
            let v_pix = (camera.offset_y - fy) / camera.scale;
            // Ray origin in world space on the plane through `center`
            // perpendicular to the view direction.
            let o = [
                camera.center[0] + u_pix * right[0] + v_pix * up[0],
                camera.center[1] + u_pix * right[1] + v_pix * up[1],
                camera.center[2] + u_pix * right[2] + v_pix * up[2],
            ];
            let rel = [o[0] - p0[0], o[1] - p0[1], o[2] - p0[2]];
            let bs = dot3(rel, s_axis);
            let bu = dot3(rel, u_axis);
            let bt = dot3(rel, t_axis);
            let qb = bs * as_s * inv_rw2 + bu * au * inv_rh2;
            let qc = bs * bs * inv_rw2 + bu * bu * inv_rh2 - 1.0;
            let disc = qb * qb - qa * qc;
            if disc < 0.0 {
                continue;
            }
            let sqrt_d = disc.sqrt();
            let lambda_body = (-qb + sqrt_d) / qa;
            let t_body = bt + lambda_body * at;
            let (lambda, hit_s, hit_u, is_cap, cap_w) = if (0.0..=len).contains(&t_body) {
                (
                    lambda_body,
                    bs + lambda_body * as_s,
                    bu + lambda_body * au,
                    false,
                    0.0,
                )
            } else {
                // Rounded cap ellipsoid at the nearer endpoint.
                let t_rel = if t_body < 0.0 { 0.0 } else { len };
                let bt_end = bt - t_rel;
                let a3 = qa + at * at * inv_cap2;
                let b3 = qb + bt_end * at * inv_cap2;
                let c3 = qc + bt_end * bt_end * inv_cap2;
                let d3 = b3 * b3 - a3 * c3;
                if d3 < 0.0 {
                    continue;
                }
                let lam = (-b3 + d3.sqrt()) / a3;
                let w_hit = bt_end + lam * at;
                let outside_ok = if t_body < 0.0 {
                    w_hit <= 1e-9
                } else {
                    w_hit >= -1e-9
                };
                if !outside_ok {
                    continue;
                }
                (lam, bs + lam * as_s, bu + lam * au, true, w_hit)
            };

            let depth = -lambda as f32;
            let idx = (py as u32 * buf.width + px as u32) as usize;
            if depth >= buf.zbuf[idx] {
                continue;
            }
            buf.zbuf[idx] = depth;
            buf.mask[idx] = 1;

            let mut normal = [
                hit_s * inv_rw2 * s_axis[0] + hit_u * inv_rh2 * u_axis[0],
                hit_s * inv_rw2 * s_axis[1] + hit_u * inv_rh2 * u_axis[1],
                hit_s * inv_rw2 * s_axis[2] + hit_u * inv_rh2 * u_axis[2],
            ];
            if is_cap {
                let w_term = cap_w * inv_cap2;
                normal[0] += w_term * t_axis[0];
                normal[1] += w_term * t_axis[1];
                normal[2] += w_term * t_axis[2];
            }
            let normal = normalize3(normal);
            let n_r = dot3(normal, right);
            let n_u = dot3(normal, up);
            let n_c = dot3(normal, cam_dir);
            let ndotl = (n_r * light[0] + n_u * light[1] + n_c * light[2]).max(0.0);
            let ndoth = (n_r * half[0] + n_u * half[1] + n_c * half[2]).max(0.0);
            let spec = ndoth.powi(28) * 0.55;
            let shade = (0.30 + 0.70 * ndotl) * height_factor;
            let mut color = [0u8; 3];
            for c in 0..3 {
                let v = f64::from(base[c]) * shade + 255.0 * spec;
                color[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            let dst_idx = idx * 3;
            if alpha >= 0.999 {
                buf.rgb[dst_idx] = color[0];
                buf.rgb[dst_idx + 1] = color[1];
                buf.rgb[dst_idx + 2] = color[2];
            } else {
                for c in 0..3 {
                    let dst = f64::from(buf.rgb[dst_idx + c]);
                    let src = f64::from(color[c]);
                    buf.rgb[dst_idx + c] = (dst + (src - dst) * alpha).round() as u8;
                }
            }
        }
    }
}

/// Render the isometric 3D view of the model through `camera`.
///
/// `z_scale` vertically exaggerates geometry (bead height scales with it so
/// stacked layers stay connected). Renders at 2x supersampling and
/// box-downsamples for crisp anti-aliased edges.
#[allow(clippy::too_many_arguments)]
pub fn render_isometric(
    model: &V2Model,
    filter: &LayerFilter,
    camera: &IsoCamera,
    z_scale: f64,
    params: &RenderParams,
    xy_shift: [f64; 2],
) -> RenderedBuffer {
    let out_w = camera.width();
    let out_h = camera.height();
    let ss = ISO_SSAA as u32;
    let w = out_w * ss;
    let h = out_h * ss;
    // Scale the camera transform for the supersampled raster: rebuild a
    // camera at the same angle/bounds by scaling scale/offsets.
    let cam_ss = IsoCamera {
        right: camera.right,
        up: camera.up,
        forward: camera.forward,
        cam_dir: camera.cam_dir,
        center: camera.center,
        scale: camera.scale * f64::from(ss),
        offset_x: camera.offset_x * f64::from(ss),
        offset_y: camera.offset_y * f64::from(ss),
        width: w,
        height: h,
    };
    let mut buf = IsoBuffers::new(w, h);
    let z_max_world = model.z_max_mm.max(1e-3);
    let z_scale = if z_scale.is_finite() && z_scale > 0.0 {
        z_scale
    } else {
        1.0
    };

    for layer in &model.layers {
        if !filter.includes(layer.index) {
            continue;
        }
        let layer_h = if layer.height_mm > 0.0 && layer.height_mm.is_finite() {
            layer.height_mm
        } else {
            DEFAULT_FALLBACK_HEIGHT_MM
        };
        let h_eff = layer_h * z_scale;
        let z_center = layer.z_mm * z_scale - h_eff * 0.5;
        let rh = h_eff * 0.5;
        let height_frac = ((layer.z_mm * z_scale) / (z_max_world * z_scale)).clamp(0.0, 1.0);
        let height_factor = 0.84 + 0.16 * height_frac;
        for seg in &layer.segments {
            if !seg.is_extrusion {
                continue;
            }
            let p0 = [
                seg.from[0] + xy_shift[0],
                seg.from[1] + xy_shift[1],
                z_center,
            ];
            let p1 = [seg.to[0] + xy_shift[0], seg.to[1] + xy_shift[1], z_center];
            let base = segment_color(seg, params.color_by);
            rasterize_capsule_3d(
                &mut buf,
                &cam_ss,
                p0,
                p1,
                seg.width_mm * 0.5,
                rh,
                base,
                1.0,
                height_factor,
            );
        }
        if params.show_travels {
            for seg in &layer.segments {
                if seg.is_extrusion {
                    continue;
                }
                let p0 = [
                    seg.from[0] + xy_shift[0],
                    seg.from[1] + xy_shift[1],
                    layer.z_mm * z_scale,
                ];
                let p1 = [
                    seg.to[0] + xy_shift[0],
                    seg.to[1] + xy_shift[1],
                    layer.z_mm * z_scale,
                ];
                let (x0, y0, _) = cam_ss.project(p0);
                let (x1, y1, _) = cam_ss.project(p1);
                draw_line(
                    &mut buf.rgb,
                    w,
                    h,
                    (x0, y0),
                    (x1, y1),
                    [112, 196, 224],
                    0.28,
                );
            }
        }
    }

    // Downsample SSAA buffer: average RGB, majority mask.
    let mut rgb = vec![0u8; out_w as usize * out_h as usize * 3];
    let mut mask = vec![0u8; out_w as usize * out_h as usize];
    let ss_u = ss as usize;
    for oy in 0..out_h {
        for ox in 0..out_w {
            let mut sum = [0u32; 3];
            let mut covered = 0u8;
            for dy in 0..ss_u {
                for dx in 0..ss_u {
                    let ix = ox as usize * ss_u + dx;
                    let iy = oy as usize * ss_u + dy;
                    let src = (iy * w as usize + ix) * 3;
                    sum[0] += u32::from(buf.rgb[src]);
                    sum[1] += u32::from(buf.rgb[src + 1]);
                    sum[2] += u32::from(buf.rgb[src + 2]);
                    covered += buf.mask[iy * w as usize + ix];
                }
            }
            let n = (ss_u * ss_u) as u32;
            let dst = (oy as usize * out_w as usize + ox as usize) * 3;
            rgb[dst] = (sum[0] / n) as u8;
            rgb[dst + 1] = (sum[1] / n) as u8;
            rgb[dst + 2] = (sum[2] / n) as u8;
            if u32::from(covered) * 2 >= n {
                mask[oy as usize * out_w as usize + ox as usize] = 1;
            }
        }
    }
    draw_legend(&mut rgb, out_w, out_h, params.color_by);
    RenderedBuffer {
        width: out_w,
        height: out_h,
        rgb,
        mask,
    }
}

// ──────────────────────────── PNG encoding ────────────────────────────────

/// Encode an RGB8 buffer as a deterministic PNG.
pub fn encode_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = Encoder::new(&mut out, width, height);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .expect("PNG header write cannot fail for a fixed-size in-memory buffer");
        writer
            .write_image_data(rgb)
            .expect("PNG image data write cannot fail for a correctly sized buffer");
    }
    out
}

// ──────────────────────────── layer selection ─────────────────────────────

/// Parse a `--layers` spec: comma-separated indices and inclusive ranges
/// (`0,5,10-20`). `all` or `*` means "no explicit filter".
pub fn parse_layer_spec(spec: &str) -> Result<Option<BTreeSet<i64>>, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") || trimmed == "*" {
        return Ok(None);
    }
    let mut set = BTreeSet::new();
    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            let start: i64 = a.trim().parse().map_err(|_| {
                format!("invalid layer range '{part}': expected start-end with integers")
            })?;
            let end: i64 = b.trim().parse().map_err(|_| {
                format!("invalid layer range '{part}': expected start-end with integers")
            })?;
            if start > end {
                return Err(format!(
                    "invalid layer range '{part}': start {start} is greater than end {end}"
                ));
            }
            if end - start > 100_000 {
                return Err(format!("layer range '{part}' is too large"));
            }
            for i in start..=end {
                set.insert(i);
            }
        } else {
            let idx: i64 = part
                .parse()
                .map_err(|_| format!("invalid layer index '{part}': expected an integer"))?;
            set.insert(idx);
        }
    }
    if set.is_empty() {
        return Err(format!("layer selection '{spec}' resolved to no layers"));
    }
    Ok(Some(set))
}

// ─────────────────────────────── CLI ──────────────────────────────────────

#[derive(Debug, Subcommand)]
pub enum VisualDebugAction {
    /// Render v2 shaded view PNGs directly from a final G-code file.
    Render(RenderArgs),
    /// Compare a PnP G-code against an OrcaSlicer reference (3-panel PNGs and
    /// quantitative parity summaries).
    Compare(compare::CompareArgs),
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    /// Input final G-code file.
    #[arg(long, value_name = "GCODE", alias = "gcode")]
    pub input: PathBuf,
    /// Output directory for PNGs and render_summary.json.
    #[arg(long, value_name = "DIR", alias = "output")]
    pub out: PathBuf,
    /// View: shaded_beads | isometric_3d | cross-section-xz | cross-section-yz.
    #[arg(long, default_value = "shaded_beads")]
    pub view: String,
    /// Layers to render: comma-separated indices/ranges (e.g. 0,5,10-20) or
    /// `all`. Defaults to all layers.
    #[arg(long)]
    pub layers: Option<String>,
    /// Override layer height in mm for ΔE width derivation.
    #[arg(long)]
    pub layer_height: Option<f64>,
    /// Fallback line width in mm used when ΔE or layer height is unusable.
    #[arg(long)]
    pub line_width: Option<f64>,
    /// Render the previous layer underneath at low opacity.
    #[arg(long, default_value_t = false)]
    pub ghost_prev_layer: bool,
    /// Overlay faint travel moves.
    #[arg(long, default_value_t = false)]
    pub show_travels: bool,
    /// Color palette: role | speed | width | tool.
    #[arg(long, default_value = "role")]
    pub color_by: String,
    /// XZ cross-section slice Y coordinate in mm or `mid`.
    #[arg(long, value_name = "MM|MID")]
    pub slice_y: Option<String>,
    /// YZ cross-section slice X coordinate in mm or `mid`.
    #[arg(long, value_name = "MM|MID")]
    pub slice_x: Option<String>,
    /// Cross-section slab thickness in mm.
    #[arg(long, default_value_t = 0.5)]
    pub slab_thickness: f64,
    /// Camera preset: iso-ne | iso-nw | front | side.
    #[arg(long, default_value = "iso-ne")]
    pub camera: String,
    /// Cutaway max layer index for isometric_3d (renders layers 0..=N).
    #[arg(long)]
    pub max_layer: Option<i64>,
    /// Vertical exaggeration for isometric_3d.
    #[arg(long, default_value_t = 1.0)]
    pub z_scale: f64,
    /// Square canvas size in pixels.
    #[arg(long, default_value_t = 1024)]
    pub size: u32,
}

/// Entry point for `pnp-cli visual-debug render|compare`.
pub fn run_cli(action: VisualDebugAction) -> Result<PathBuf, String> {
    match action {
        VisualDebugAction::Render(args) => run_render(args),
        VisualDebugAction::Compare(args) => compare::run_compare_cli(args),
    }
}

fn validate_size(size: u32) -> Result<(u32, u32), String> {
    if !(64..=4096).contains(&size) {
        return Err(format!("--size must be between 64 and 4096, got {size}"));
    }
    Ok((size, size))
}

fn read_model(path: &Path, opts: &ModelBuildOptions) -> Result<(String, V2Model), String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let model = V2Model::build(&text, opts);
    if !model
        .layers
        .iter()
        .any(|l| l.segments.iter().any(|s| s.is_extrusion))
    {
        return Err(format!(
            "{}: no extruding moves found; nothing to render",
            path.display()
        ));
    }
    Ok((text, model))
}

fn write_png_file(path: &Path, width: u32, height: u32, rgb: &[u8]) -> Result<(), String> {
    let bytes = encode_png(width, height, rgb);
    fs::write(path, bytes).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn run_render(args: RenderArgs) -> Result<PathBuf, String> {
    let view = RenderViewKind::parse(&args.view)?;
    let color_by = V2ColorBy::parse(&args.color_by)?;
    let camera_preset = CameraPreset::parse(&args.camera)?;
    let (width, height) = validate_size(args.size)?;
    if let Some(h) = args.layer_height {
        if !(h.is_finite() && h > 0.0) {
            return Err(format!(
                "--layer-height must be positive and finite, got {h}"
            ));
        }
    }
    if let Some(w) = args.line_width {
        if !(w.is_finite() && w > 0.0) {
            return Err(format!("--line-width must be positive and finite, got {w}"));
        }
    }
    if !(args.z_scale.is_finite() && args.z_scale > 0.0) {
        return Err(format!(
            "--z-scale must be positive and finite, got {}",
            args.z_scale
        ));
    }
    if let Some(max_layer) = args.max_layer {
        if max_layer < 0 {
            return Err(format!("--max-layer must be >= 0, got {max_layer}"));
        }
    }

    let build_opts = ModelBuildOptions {
        layer_height_override_mm: args.layer_height,
        line_width_fallback_mm: args.line_width.unwrap_or(DEFAULT_LINE_WIDTH_MM),
    };
    let (_text, model) = read_model(&args.input, &build_opts)?;
    let selected_layers = match args.layers.as_deref() {
        Some(spec) => parse_layer_spec(spec)?,
        None => None,
    };
    if let Some(set) = &selected_layers {
        let missing: Vec<String> = set
            .iter()
            .filter(|idx| model.layer_position(**idx).is_none())
            .map(|idx| idx.to_string())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "requested layer(s) not present in {}: {}",
                args.input.display(),
                missing.join(", ")
            ));
        }
    }
    let params = RenderParams {
        color_by,
        show_travels: args.show_travels,
        ghost_prev_layer: args.ghost_prev_layer,
    };

    fs::create_dir_all(&args.out)
        .map_err(|e| format!("failed to create {}: {e}", args.out.display()))?;

    let mut images: Vec<Value> = Vec::new();
    let mut layer_records: Vec<i64> = Vec::new();

    match view {
        RenderViewKind::ShadedBeads => {
            let bounds = model.effective_bounds(true);
            let viewport = bounds.to_viewport_with_margin();
            for (pos, layer) in model.layers.iter().enumerate() {
                if let Some(set) = &selected_layers {
                    if !set.contains(&layer.index) {
                        continue;
                    }
                }
                let rendered = render_shaded_beads_layer(
                    &model,
                    pos,
                    viewport,
                    width,
                    height,
                    &params,
                    [0.0, 0.0],
                );
                let filename = format!("shaded_beads_layer_{}.png", layer.index);
                write_png_file(&args.out.join(&filename), width, height, &rendered.rgb)?;
                layer_records.push(layer.index);
                images.push(json!({
                    "layer_index": layer.index,
                    "z_mm": layer.z_mm,
                    "height_mm": layer.height_mm,
                    "png_path": filename,
                }));
            }
        }
        RenderViewKind::CrossSectionXz | RenderViewKind::CrossSectionYz => {
            let plane = if view == RenderViewKind::CrossSectionXz {
                CrossSectionPlane::Xz
            } else {
                CrossSectionPlane::Yz
            };
            match (plane, args.slice_y.as_deref(), args.slice_x.as_deref()) {
                (CrossSectionPlane::Xz, _, Some(_)) => {
                    return Err(
                        "--slice-x is for cross-section-yz; use --slice-y for cross-section-xz"
                            .to_string(),
                    )
                }
                (CrossSectionPlane::Yz, Some(_), _) => {
                    return Err(
                        "--slice-y is for cross-section-xz; use --slice-x for cross-section-yz"
                            .to_string(),
                    )
                }
                _ => {}
            }
            let bounds = model.effective_bounds(true);
            let slice_arg = args.slice_y.as_deref().or(args.slice_x.as_deref());
            let spec = CrossSectionSpec::resolve(plane, slice_arg, bounds, args.slab_thickness)?;
            let (h_min, h_max) = match plane {
                CrossSectionPlane::Xz => (bounds.min_x, bounds.max_x),
                CrossSectionPlane::Yz => (bounds.min_y, bounds.max_y),
            };
            let filter = LayerFilter {
                only: selected_layers.clone(),
                max_index: None,
            };
            let rendered = render_cross_section(
                &model,
                spec,
                &filter,
                (h_min, h_max),
                (0.0, model.z_max_mm.max(0.0)),
                width,
                height,
                &params,
                [0.0, 0.0],
            );
            let filename = match plane {
                CrossSectionPlane::Xz => "cross_section_xz.png".to_string(),
                CrossSectionPlane::Yz => "cross_section_yz.png".to_string(),
            };
            write_png_file(&args.out.join(&filename), width, height, &rendered.rgb)?;
            images.push(json!({
                "view": plane.name(),
                "plane_mm": spec.plane_mm,
                "slab_thickness_mm": spec.slab_thickness_mm,
                "png_path": filename,
            }));
        }
        RenderViewKind::Isometric3d => {
            let bounds = model.effective_bounds(true);
            let camera = IsoCamera::new(
                camera_preset,
                bounds,
                model.z_max_mm * args.z_scale,
                width,
                height,
            );
            let cut_indices: Vec<i64> = match &selected_layers {
                Some(set) => {
                    let mut v: Vec<i64> = model
                        .layers
                        .iter()
                        .map(|l| l.index)
                        .filter(|idx| set.contains(idx))
                        .collect();
                    v.sort_unstable();
                    v
                }
                None => vec![args
                    .max_layer
                    .unwrap_or_else(|| model.layers.last().map_or(0, |l| l.index))],
            };
            let progressive = selected_layers.is_some();
            for cut in cut_indices {
                let filter = LayerFilter {
                    only: None,
                    max_index: Some(args.max_layer.map_or(cut, |m| m.min(cut))),
                };
                let rendered =
                    render_isometric(&model, &filter, &camera, args.z_scale, &params, [0.0, 0.0]);
                let (filename, layer_idx) = if progressive {
                    (format!("isometric_3d_layer_{cut}.png"), Some(cut))
                } else {
                    ("isometric_3d.png".to_string(), None)
                };
                write_png_file(&args.out.join(&filename), width, height, &rendered.rgb)?;
                if let Some(idx) = layer_idx {
                    layer_records.push(idx);
                }
                images.push(json!({
                    "view": "isometric_3d",
                    "camera": camera_preset.name(),
                    "max_layer": filter.max_index,
                    "z_scale": args.z_scale,
                    "layer_index": layer_idx,
                    "png_path": filename,
                }));
            }
        }
    }

    let summary = json!({
        "schema_version": "2.0.0",
        "tool": "pnp-cli visual-debug render",
        "input": args.input.display().to_string(),
        "view": view.name(),
        "color_by": color_by.name(),
        "canvas": { "width": width, "height": height },
        "layers_rendered": layer_records,
        "images": images,
        "legend": legend_summary(color_by),
        "filament_diameters_mm": model.filament_diameters_mm,
        "z_max_mm": model.z_max_mm,
        "warnings": model.warnings,
    });
    let summary_path = args.out.join("render_summary.json");
    let summary_bytes = serde_json::to_vec_pretty(&summary)
        .map_err(|e| format!("failed to serialize render summary: {e}"))?;
    fs::write(&summary_path, summary_bytes)
        .map_err(|e| format!("failed to write {}: {e}", summary_path.display()))?;
    Ok(summary_path)
}

// ─────────────────────────────── tests ────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bead_width_follows_closed_form_flow_equation() {
        // Hand-derived: d=1.75 → filament area π(0.875)² = 2.4052818754 mm²;
        // ΔE=0.1 mm over L=10 mm, h=0.2 mm:
        // A = 0.1·2.4052818754/10 = 0.02405281875 mm²
        // w = A/h + h·(1−π/4) = 0.12026409377 + 0.04292036732
        //   = 0.16318446109 mm.
        let w = bead_width_mm(0.1, 10.0, 0.2, 1.75, 0.4);
        assert!(
            (w - 0.163_184_461).abs() < 1e-6,
            "expected hand-derived width 0.163184461, got {w}"
        );
    }

    #[test]
    fn bead_width_clamps_to_sane_bounds_and_falls_back() {
        assert_eq!(
            bead_width_mm(1e-6, 100.0, 0.2, 1.75, 0.4),
            MIN_BEAD_WIDTH_MM
        );
        assert_eq!(bead_width_mm(100.0, 1.0, 0.2, 1.75, 0.4), MAX_BEAD_WIDTH_MM);
        assert_eq!(bead_width_mm(0.0, 10.0, 0.2, 1.75, 0.42), 0.42);
        assert_eq!(bead_width_mm(0.1, 10.0, 0.0, 1.75, 0.38), 0.38);
        assert_eq!(bead_width_mm(0.1, 10.0, -1.0, 1.75, 0.38), 0.38);
    }

    #[test]
    fn semantic_role_colors_are_distinct_and_custom_roles_hash_deterministically() {
        assert_eq!(role_color("Outer wall"), COLOR_OUTER_WALL);
        assert_eq!(role_color("Inner wall"), COLOR_INNER_WALL);
        assert_eq!(role_color("Top surface"), COLOR_TOP_SOLID);
        assert_eq!(role_color("Bottom surface"), COLOR_BOTTOM_SOLID);
        assert_eq!(role_color("Internal solid infill"), COLOR_INTERNAL_SOLID);
        assert_eq!(role_color("Sparse infill"), COLOR_SPARSE_INFILL);
        assert_eq!(role_color("Gap fill"), COLOR_GAP_FILL);
        assert_eq!(role_color("Ironing"), COLOR_IRONING);
        assert_eq!(role_color("Support"), COLOR_SUPPORT);
        assert_eq!(role_color("Support interface"), COLOR_SUPPORT_INTERFACE);
        assert_eq!(role_color("Brim"), COLOR_BRIM_SKIRT);
        assert_eq!(role_color("Skirt"), COLOR_BRIM_SKIRT);
        let distinct = [
            COLOR_OUTER_WALL,
            COLOR_INNER_WALL,
            COLOR_TOP_SOLID,
            COLOR_BOTTOM_SOLID,
            COLOR_INTERNAL_SOLID,
            COLOR_SPARSE_INFILL,
            COLOR_GAP_FILL,
            COLOR_IRONING,
            COLOR_SUPPORT,
            COLOR_SUPPORT_INTERFACE,
            COLOR_BRIM_SKIRT,
        ];
        for i in 0..distinct.len() {
            for j in (i + 1)..distinct.len() {
                assert_ne!(
                    distinct[i], distinct[j],
                    "semantic role colors {i} and {j} must be distinguishable"
                );
            }
        }
        let custom_a = role_color("My Custom A");
        assert_eq!(custom_a, role_color("My Custom A"));
        assert!(CUSTOM_ROLE_PALETTE.contains(&custom_a));
        assert_ne!(custom_a, role_color("Support interface"));
    }

    #[test]
    fn speed_and_width_heatmaps_span_their_fixed_domains() {
        assert_eq!(speed_color(0.0), [24, 48, 224]);
        assert_eq!(speed_color(300.0), [238, 48, 36]);
        assert_ne!(speed_color(60.0), speed_color(200.0));
        assert_eq!(width_color(0.0), [58, 32, 130]);
        assert_eq!(width_color(1.5), [255, 232, 120]);
        assert_ne!(width_color(0.2), width_color(0.8));
    }

    #[test]
    fn layer_spec_parser_handles_lists_ranges_and_all() {
        assert_eq!(parse_layer_spec("all").unwrap(), None);
        assert_eq!(
            parse_layer_spec("0,2,4-6")
                .unwrap()
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            vec![0, 2, 4, 5, 6]
        );
        assert!(parse_layer_spec("5-2").is_err());
        assert!(parse_layer_spec("abc").is_err());
    }

    #[test]
    fn font_glyphs_are_non_empty_for_letters_and_digits() {
        for ch in ('A'..='Z').chain('0'..='9') {
            let rows = glyph_rows(ch);
            assert!(
                rows.iter().any(|r| *r != 0),
                "glyph {ch} must draw at least one pixel"
            );
        }
        assert_eq!(glyph_rows('a'), glyph_rows('A'));
        assert!(text_width_px("AB", 2) > 0);
    }
}
