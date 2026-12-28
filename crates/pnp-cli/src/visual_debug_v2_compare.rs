#![allow(missing_docs)]

//! Visual Debugger v2 — `compare` subcommand (Rule 8 PnP-vs-OrcaSlicer
//! visual diff).
//!
//! Aligns layers by nearest Z (or by index), aligns XY by shared bounding-box
//! centroid while reporting the raw `(ΔX, ΔY)` shift, renders matched
//! viewports for both files, and writes:
//!
//! - `layer_<n>_compare.png` (or `layer_<n>_<view>_compare.png` when more
//!   than one view is selected) — `[PnP] | [OrcaSlicer] | [Coverage Diff]`
//!   with a crisp bitmap-font header strip.
//! - `compare_summary.json` — per-role move counts/length/volume + ratios,
//!   per-layer coverage IoU / PnP-only / Orca-only, raw XY shift, ΔZ, and
//!   automatic warning flags.
//! - `compare_summary.md` — the same parity report in Markdown.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use clap::Args;
use serde_json::{json, Value};

use super::{
    draw_text, encode_png, fill_rect, parse_layer_spec, render_cross_section, render_isometric,
    render_shaded_beads_layer, set_pixel, text_width_px, CameraPreset, CrossSectionPlane,
    CrossSectionSpec, IsoCamera, LayerFilter, ModelBuildOptions, RenderParams, V2ColorBy, V2Model,
    DEFAULT_LINE_WIDTH_MM,
};

/// Automatic warning threshold for per-role move-count / volume divergence.
pub const ROLE_DIVERGENCE_WARN_FACTOR: f64 = 2.0;
/// Automatic warning threshold for uncovered Orca reference coverage
/// (`orca_only_pct` of the union) per rendered layer.
pub const UNCOVERED_GAP_WARN_PCT: f64 = 5.0;

const DIFF_MATCHED: [u8; 3] = [54, 200, 96];
const DIFF_PNP_ONLY: [u8; 3] = [232, 64, 56];
const DIFF_ORCA_ONLY: [u8; 3] = [64, 132, 244];
const HEADER_BG: [u8; 3] = [18, 21, 26];
const HEADER_TEXT: [u8; 3] = [232, 237, 244];
const COMPOSITE_GAP: [u8; 3] = [10, 12, 16];

#[derive(Debug, Args)]
pub struct CompareArgs {
    /// PnP final G-code file.
    #[arg(long, value_name = "GCODE")]
    pub pnp: PathBuf,
    /// OrcaSlicer reference final G-code file.
    #[arg(long = "ref", value_name = "GCODE")]
    pub ref_: PathBuf,
    /// Output directory for composite PNGs + compare_summary.{json,md}.
    #[arg(long, value_name = "DIR", alias = "output")]
    pub out: PathBuf,
    /// PnP layers to compare (comma-separated indices/ranges) or `all`.
    #[arg(long)]
    pub layers: Option<String>,
    /// Align layers by matching layer index instead of nearest Z.
    #[arg(long, default_value_t = false)]
    pub align_by_index: bool,
    /// Comma-separated views: shaded_beads, isometric_3d, cross_section
    /// (or `all`).
    #[arg(long, default_value = "shaded_beads")]
    pub views: String,
    /// Override layer height in mm for ΔE width derivation.
    #[arg(long)]
    pub layer_height: Option<f64>,
    /// Fallback line width in mm used when ΔE or layer height is unusable.
    #[arg(long)]
    pub line_width: Option<f64>,
    /// Color palette for the PnP/Orca panels: role | speed | width | tool.
    #[arg(long, default_value = "role")]
    pub color_by: String,
    /// Render the previous layer underneath at low opacity in both panels.
    #[arg(long, default_value_t = false)]
    pub ghost_prev_layer: bool,
    /// Overlay faint travel moves in both panels.
    #[arg(long, default_value_t = false)]
    pub show_travels: bool,
    /// YZ cross-section slice X coordinate in mm or `mid`.
    #[arg(long, value_name = "MM|MID")]
    pub slice_x: Option<String>,
    /// XZ cross-section slice Y coordinate in mm or `mid`.
    #[arg(long, value_name = "MM|MID")]
    pub slice_y: Option<String>,
    /// Cross-section slab thickness in mm.
    #[arg(long, default_value_t = 0.5)]
    pub slab_thickness: f64,
    /// Camera preset for isometric_3d: iso-ne | iso-nw | front | side.
    #[arg(long, default_value = "iso-ne")]
    pub camera: String,
    /// Vertical exaggeration for isometric_3d.
    #[arg(long, default_value_t = 1.0)]
    pub z_scale: f64,
    /// Per-panel square size in pixels (composite width is 3 panels + gaps).
    #[arg(long, default_value_t = 512)]
    pub panel_size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompareView {
    ShadedBeads,
    Isometric3d,
    CrossSection(CrossSectionPlane),
}

impl CompareView {
    fn token(self) -> &'static str {
        match self {
            Self::ShadedBeads => "shaded_beads",
            Self::Isometric3d => "isometric_3d",
            Self::CrossSection(_) => "cross_section",
        }
    }

    fn label(self) -> String {
        match self {
            Self::ShadedBeads => "shaded_beads".to_string(),
            Self::Isometric3d => "isometric_3d".to_string(),
            Self::CrossSection(CrossSectionPlane::Xz) => "cross_section(xz)".to_string(),
            Self::CrossSection(CrossSectionPlane::Yz) => "cross_section(yz)".to_string(),
        }
    }
}

fn parse_compare_views(
    spec: &str,
    slice_x: Option<&str>,
    slice_y: Option<&str>,
) -> Result<Vec<CompareView>, String> {
    if slice_x.is_some() && slice_y.is_some() {
        return Err(
            "pass at most one of --slice-x (for cross-section-yz) or --slice-y (for cross-section-xz)"
                .to_string(),
        );
    }
    let default_plane = if slice_x.is_some() {
        CrossSectionPlane::Yz
    } else {
        CrossSectionPlane::Xz
    };
    let mut views: Vec<CompareView> = Vec::new();
    let raw = spec.trim();
    if raw.eq_ignore_ascii_case("all") {
        views.push(CompareView::ShadedBeads);
        views.push(CompareView::Isometric3d);
        views.push(CompareView::CrossSection(default_plane));
        return Ok(views);
    }
    for token in raw.split(',') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let normalized = token.to_ascii_lowercase().replace('-', "_");
        let view = match normalized.as_str() {
            "shaded_beads" | "shaded" => CompareView::ShadedBeads,
            "isometric_3d" | "isometric" | "iso" => CompareView::Isometric3d,
            "cross_section" | "cross_section_xz" | "xz" => {
                if slice_x.is_some() && normalized == "cross_section_xz" {
                    return Err(
                        "--slice-x selects the YZ plane; use cross_section_yz or omit the plane"
                            .to_string(),
                    );
                }
                CompareView::CrossSection(default_plane)
            }
            "cross_section_yz" | "yz" => {
                if slice_y.is_some() {
                    return Err(
                        "--slice-y selects the XZ plane; use cross_section_xz or omit the plane"
                            .to_string(),
                    );
                }
                CompareView::CrossSection(CrossSectionPlane::Yz)
            }
            other => {
                return Err(format!(
                    "invalid --views entry '{other}': expected shaded_beads, isometric_3d, or cross_section"
                ))
            }
        };
        if !views.contains(&view) {
            views.push(view);
        }
    }
    if views.is_empty() {
        return Err("--views resolved to no views".to_string());
    }
    Ok(views)
}

#[derive(Debug, Clone)]
struct LayerPair {
    pnp_pos: usize,
    pnp_index: i64,
    pnp_z: Option<f64>,
    ref_pos: usize,
    ref_index: i64,
    ref_z: Option<f64>,
    delta_z_mm: Option<f64>,
}

fn align_layers(
    pnp: &V2Model,
    reference: &V2Model,
    selected: Option<&BTreeSet<i64>>,
    align_by_index: bool,
) -> (Vec<LayerPair>, Vec<String>) {
    let mut pairs = Vec::new();
    let mut warnings = Vec::new();
    for (pnp_pos, pnp_layer) in pnp.layers.iter().enumerate() {
        if let Some(set) = selected {
            if !set.contains(&pnp_layer.index) {
                continue;
            }
        }
        if align_by_index {
            let Some((ref_pos, ref_layer)) = reference
                .layers
                .iter()
                .enumerate()
                .find(|(_, l)| l.index == pnp_layer.index)
            else {
                warnings.push(format!(
                    "layer alignment by index: PnP layer {} has no OrcaSlicer layer with the same index; skipped",
                    pnp_layer.index
                ));
                continue;
            };
            let delta = match (pnp_layer.z_marker_mm, ref_layer.z_marker_mm) {
                (Some(a), Some(b)) => Some(a - b),
                _ => None,
            };
            pairs.push(LayerPair {
                pnp_pos,
                pnp_index: pnp_layer.index,
                pnp_z: pnp_layer.z_marker_mm,
                ref_pos,
                ref_index: ref_layer.index,
                ref_z: ref_layer.z_marker_mm,
                delta_z_mm: delta,
            });
        } else {
            let Some(pnp_z) = pnp_layer.z_marker_mm else {
                warnings.push(format!(
                    "nearest-Z alignment: PnP layer {} has no ;Z: marker; skipped",
                    pnp_layer.index
                ));
                continue;
            };
            let mut best: Option<(usize, &super::V2Layer, f64)> = None;
            for (ref_pos, ref_layer) in reference.layers.iter().enumerate() {
                let Some(ref_z) = ref_layer.z_marker_mm else {
                    continue;
                };
                let diff = (pnp_z - ref_z).abs();
                match best {
                    Some((_, _, best_diff)) if diff >= best_diff - 1e-12 => {}
                    _ => best = Some((ref_pos, ref_layer, diff)),
                }
            }
            let Some((ref_pos, ref_layer, _)) = best else {
                warnings.push(format!(
                    "nearest-Z alignment: OrcaSlicer file has no ;Z:-marked layer to match PnP layer {}; skipped",
                    pnp_layer.index
                ));
                continue;
            };
            let ref_z = ref_layer.z_marker_mm;
            let delta = match (pnp_layer.z_marker_mm, ref_z) {
                (Some(a), Some(b)) => Some(a - b),
                _ => None,
            };
            pairs.push(LayerPair {
                pnp_pos,
                pnp_index: pnp_layer.index,
                pnp_z: pnp_layer.z_marker_mm,
                ref_pos,
                ref_index: ref_layer.index,
                ref_z,
                delta_z_mm: delta,
            });
        }
    }
    (pairs, warnings)
}

fn round6(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 1_000_000.0).round() / 1_000_000.0
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 1_000.0).round() / 1_000.0
}

/// `(ratio pnp/ref as Option, symmetric divergence Option, warning flag)`.
fn ratio_metrics(pnp_value: f64, ref_value: f64) -> (Option<f64>, Option<f64>, bool) {
    if pnp_value <= 0.0 && ref_value <= 0.0 {
        return (Some(1.0), Some(1.0), false);
    }
    if ref_value <= 0.0 {
        // PnP has this role, Orca has none: infinite divergence.
        return (None, None, true);
    }
    let ratio = pnp_value / ref_value;
    if pnp_value <= 0.0 {
        // Orca has this role, PnP has none.
        return (Some(0.0), None, true);
    }
    let divergence = ratio.max(1.0 / ratio);
    let warn = !(1.0 / ROLE_DIVERGENCE_WARN_FACTOR..=ROLE_DIVERGENCE_WARN_FACTOR).contains(&ratio);
    (Some(ratio), Some(divergence), warn)
}

fn ratio_label(ratio: Option<f64>) -> String {
    match ratio {
        Some(r) => format!("{r:.2}x"),
        None => "n/a (ref=0)".to_string(),
    }
}

fn build_role_parity(
    pnp: &V2Model,
    reference: &V2Model,
) -> (Vec<Value>, Vec<Value>, Vec<String>, Value) {
    let pnp_stats = pnp.role_stats();
    let ref_stats = reference.role_stats();
    let mut roles: BTreeSet<String> = BTreeSet::new();
    roles.extend(pnp_stats.keys().cloned());
    roles.extend(ref_stats.keys().cloned());

    let mut rows: Vec<Value> = Vec::new();
    let mut flags: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut total_pnp = super::RoleTotals::default();
    let mut total_ref = super::RoleTotals::default();

    for role in roles {
        let p = pnp_stats.get(&role).copied().unwrap_or_default();
        let r = ref_stats.get(&role).copied().unwrap_or_default();
        total_pnp.move_count += p.move_count;
        total_pnp.filament_length_mm += p.filament_length_mm;
        total_pnp.volume_mm3 += p.volume_mm3;
        total_ref.move_count += r.move_count;
        total_ref.filament_length_mm += r.filament_length_mm;
        total_ref.volume_mm3 += r.volume_mm3;

        let (move_ratio, move_div, move_warn) =
            ratio_metrics(p.move_count as f64, r.move_count as f64);
        let (len_ratio, _len_div, _len_warn) =
            ratio_metrics(p.filament_length_mm, r.filament_length_mm);
        let (vol_ratio, vol_div, vol_warn) = ratio_metrics(p.volume_mm3, r.volume_mm3);
        let any_warn = move_warn || vol_warn;

        if move_warn {
            let detail = match move_ratio {
                Some(ratio) => format!(
                    "{ratio:.2}x (PnP {} vs Orca {})",
                    p.move_count, r.move_count
                ),
                None => format!("PnP {} vs Orca 0 (reference has none)", p.move_count),
            };
            warnings.push(format!(
                "role '{role}' move_count diverges >{ROLE_DIVERGENCE_WARN_FACTOR:.1}x: {detail}"
            ));
            flags.push(json!({
                "role": role,
                "metric": "move_count",
                "pnp": p.move_count,
                "ref": r.move_count,
                "ratio": move_ratio.map(round6),
                "divergence": move_div.map(round6),
            }));
        }
        if vol_warn {
            let detail = match vol_ratio {
                Some(ratio) => format!(
                    "{ratio:.2}x (PnP {:.4} vs Orca {:.4} mm³)",
                    p.volume_mm3, r.volume_mm3
                ),
                None => format!("PnP {:.4} vs Orca 0 mm³ (reference has none)", p.volume_mm3),
            };
            warnings.push(format!(
                "role '{role}' volume_mm3 diverges >{ROLE_DIVERGENCE_WARN_FACTOR:.1}x: {detail}"
            ));
            flags.push(json!({
                "role": role,
                "metric": "volume_mm3",
                "pnp": round6(p.volume_mm3),
                "ref": round6(r.volume_mm3),
                "ratio": vol_ratio.map(round6),
                "divergence": vol_div.map(round6),
            }));
        }

        rows.push(json!({
            "role": role,
            "pnp_move_count": p.move_count,
            "ref_move_count": r.move_count,
            "move_count_ratio": move_ratio.map(round6),
            "move_count_divergence": move_div.map(round6),
            "move_count_warning": move_warn,
            "pnp_filament_length_mm": round6(p.filament_length_mm),
            "ref_filament_length_mm": round6(r.filament_length_mm),
            "filament_length_ratio": len_ratio.map(round6),
            "pnp_volume_mm3": round6(p.volume_mm3),
            "ref_volume_mm3": round6(r.volume_mm3),
            "volume_ratio": vol_ratio.map(round6),
            "volume_divergence": vol_div.map(round6),
            "volume_warning": vol_warn,
            "warning": any_warn,
        }));
    }

    let (total_move_ratio, _, total_move_warn) =
        ratio_metrics(total_pnp.move_count as f64, total_ref.move_count as f64);
    let (total_vol_ratio, _, total_vol_warn) =
        ratio_metrics(total_pnp.volume_mm3, total_ref.volume_mm3);
    let totals = json!({
        "pnp_move_count": total_pnp.move_count,
        "ref_move_count": total_ref.move_count,
        "move_count_ratio": total_move_ratio.map(round6),
        "pnp_filament_length_mm": round6(total_pnp.filament_length_mm),
        "ref_filament_length_mm": round6(total_ref.filament_length_mm),
        "pnp_volume_mm3": round6(total_pnp.volume_mm3),
        "ref_volume_mm3": round6(total_ref.volume_mm3),
        "volume_ratio": total_vol_ratio.map(round6),
        "warning": total_move_warn || total_vol_warn,
    });

    (rows, flags, warnings, totals)
}

struct CoverageStats {
    matched_px: u64,
    pnp_only_px: u64,
    orca_only_px: u64,
    union_px: u64,
    iou: f64,
    matched_pct: f64,
    pnp_only_pct: f64,
    orca_only_pct: f64,
}

fn coverage_stats(pnp_mask: &[u8], ref_mask: &[u8]) -> CoverageStats {
    let mut matched = 0u64;
    let mut pnp_only = 0u64;
    let mut orca_only = 0u64;
    for i in 0..pnp_mask.len().min(ref_mask.len()) {
        match (pnp_mask[i] != 0, ref_mask[i] != 0) {
            (true, true) => matched += 1,
            (true, false) => pnp_only += 1,
            (false, true) => orca_only += 1,
            (false, false) => {}
        }
    }
    let union = matched + pnp_only + orca_only;
    let (iou, matched_pct, pnp_only_pct, orca_only_pct) = if union == 0 {
        (1.0, 100.0, 0.0, 0.0)
    } else {
        let u = union as f64;
        (
            matched as f64 / u,
            matched as f64 / u * 100.0,
            pnp_only as f64 / u * 100.0,
            orca_only as f64 / u * 100.0,
        )
    };
    CoverageStats {
        matched_px: matched,
        pnp_only_px: pnp_only,
        orca_only_px: orca_only,
        union_px: union,
        iou,
        matched_pct,
        pnp_only_pct,
        orca_only_pct,
    }
}

fn diff_panel(width: u32, height: u32, pnp_mask: &[u8], ref_mask: &[u8]) -> Vec<u8> {
    let mut rgb = vec![0u8; width as usize * height as usize * 3];
    for i in 0..width as usize * height as usize {
        let color = match (
            pnp_mask.get(i).copied().unwrap_or(0) != 0,
            ref_mask.get(i).copied().unwrap_or(0) != 0,
        ) {
            (true, true) => DIFF_MATCHED,
            (true, false) => DIFF_PNP_ONLY,
            (false, true) => DIFF_ORCA_ONLY,
            (false, false) => super::BACKGROUND,
        };
        rgb[i * 3] = color[0];
        rgb[i * 3 + 1] = color[1];
        rgb[i * 3 + 2] = color[2];
    }
    rgb
}

fn blit_panel(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    ox: i64,
    oy: i64,
) {
    for y in 0..src_h {
        for x in 0..src_w {
            let src_idx = (y as usize * src_w as usize + x as usize) * 3;
            set_pixel(
                dst,
                dst_w,
                dst_h,
                ox + i64::from(x),
                oy + i64::from(y),
                [src[src_idx], src[src_idx + 1], src[src_idx + 2]],
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn composite_panel_png(
    pnp_rgb: &[u8],
    ref_rgb: &[u8],
    diff_rgb: &[u8],
    panel_size: u32,
    header_line: &str,
    compact_header: &str,
) -> Vec<u8> {
    let gap: u32 = 2;
    let total_w = panel_size * 3 + gap * 2;
    let full_scale2_fits = text_width_px(header_line, 2) + 20 <= total_w;
    let full_scale1_fits = text_width_px(header_line, 1) + 20 <= total_w;
    let (header_scale, header_text) = if full_scale2_fits {
        (2u32, header_line)
    } else if full_scale1_fits {
        (1u32, header_line)
    } else {
        (1u32, compact_header)
    };
    let text_h = 7 * header_scale;
    let header_h = text_h + 14;
    let total_h = header_h + panel_size;
    let mut rgb = vec![0u8; total_w as usize * total_h as usize * 3];
    // Fill header strip, gap columns, and background.
    fill_rect(
        &mut rgb,
        total_w,
        total_h,
        0,
        0,
        i64::from(total_w) - 1,
        i64::from(total_h) - 1,
        super::BACKGROUND,
        1.0,
    );
    fill_rect(
        &mut rgb,
        total_w,
        total_h,
        0,
        0,
        i64::from(total_w) - 1,
        i64::from(header_h) - 1,
        HEADER_BG,
        1.0,
    );
    draw_text(
        &mut rgb,
        total_w,
        total_h,
        8,
        i64::from((header_h - text_h) / 2),
        header_scale,
        HEADER_TEXT,
        header_text,
    );
    let mut oy = i64::from(header_h);
    let panel_y = oy;
    blit_panel(
        &mut rgb, total_w, total_h, pnp_rgb, panel_size, panel_size, 0, oy,
    );
    oy = panel_y;
    blit_panel(
        &mut rgb,
        total_w,
        total_h,
        ref_rgb,
        panel_size,
        panel_size,
        i64::from(panel_size + gap),
        oy,
    );
    oy = panel_y;
    blit_panel(
        &mut rgb,
        total_w,
        total_h,
        diff_rgb,
        panel_size,
        panel_size,
        i64::from(2 * (panel_size + gap)),
        oy,
    );
    // Column dividers in the gap columns.
    for gap_x in [panel_size, panel_size * 2 + gap] {
        for y in header_h..total_h {
            set_pixel(
                &mut rgb,
                total_w,
                total_h,
                i64::from(gap_x),
                i64::from(y),
                COMPOSITE_GAP,
            );
            set_pixel(
                &mut rgb,
                total_w,
                total_h,
                i64::from(gap_x + 1),
                i64::from(y),
                COMPOSITE_GAP,
            );
        }
    }
    // Panel captions with dark plaques so they stay legible over any geometry.
    let cap_scale: u32 = if panel_size >= 360 { 2 } else { 1 };
    let captions = ["[PnP]", "[OrcaSlicer]", "[Coverage Diff]"];
    for (i, caption) in captions.iter().enumerate() {
        let x0 = (i as u32 * (panel_size + gap) + 6) as i64;
        let y0 = i64::from(header_h) + 6;
        let tw = i64::from(text_width_px(caption, cap_scale));
        let th = i64::from(7 * cap_scale);
        fill_rect(
            &mut rgb,
            total_w,
            total_h,
            x0 - 3,
            y0 - 3,
            x0 + tw + 3,
            y0 + th + 3,
            [12, 14, 18],
            0.72,
        );
        draw_text(
            &mut rgb,
            total_w,
            total_h,
            x0,
            y0,
            cap_scale,
            HEADER_TEXT,
            caption,
        );
    }
    // Coverage diff legend line at the bottom-left of the third panel.
    let diff_legend = "GREEN MATCHED  RED PNP-ONLY  BLUE ORCA-ONLY";
    let legend_scale: u32 = 1;
    let lx = i64::from(2 * (panel_size + gap)) + 6;
    let ly = i64::from(total_h) - 6 - i64::from(7 * legend_scale);
    fill_rect(
        &mut rgb,
        total_w,
        total_h,
        lx - 3,
        ly - 3,
        lx + i64::from(text_width_px(diff_legend, legend_scale)) + 3,
        ly + i64::from(7 * legend_scale) + 3,
        [12, 14, 18],
        0.72,
    );
    draw_text(
        &mut rgb,
        total_w,
        total_h,
        lx,
        ly,
        legend_scale,
        HEADER_TEXT,
        diff_legend,
    );
    encode_png(total_w, total_h, &rgb)
}

fn fmt_f64_opt(v: Option<f64>, decimals: usize) -> String {
    match v {
        Some(x) => format!("{x:.decimals$}"),
        None => "n/a".to_string(),
    }
}

fn write_summary_markdown(
    args: &CompareArgs,
    alignment_mode: &str,
    raw_shift: [f64; 2],
    applied_shift: [f64; 2],
    views: &[CompareView],
    layer_rows: &[Value],
    role_rows: &[Value],
    totals: &Value,
    warnings: &[String],
    flags: &[Value],
) -> String {
    let mut md = String::new();
    md.push_str("# Visual Debug Compare Summary\n\n");
    md.push_str(&format!("- **PnP:** `{}`\n", args.pnp.display()));
    md.push_str(&format!(
        "- **Reference (OrcaSlicer):** `{}`\n",
        args.ref_.display()
    ));
    md.push_str(&format!("- **Alignment mode:** {alignment_mode}\n"));
    md.push_str(&format!(
        "- **Raw XY shift (PnP − Ref):** dx = {:+.4} mm, dy = {:+.4} mm (applied to PnP: dx = {:+.4} mm, dy = {:+.4} mm)\n",
        raw_shift[0], raw_shift[1], applied_shift[0], applied_shift[1]
    ));
    md.push_str(&format!(
        "- **Views:** {}\n",
        views
            .iter()
            .map(|v| v.label())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    md.push_str(&format!("- **Layers compared:** {}\n", layer_rows.len()));
    md.push_str(&format!(
        "- **Thresholds:** role move-count/volume divergence > {:.1}×; uncovered gap (Orca-only) > {:.1}%\n",
        ROLE_DIVERGENCE_WARN_FACTOR, UNCOVERED_GAP_WARN_PCT
    ));
    md.push_str(&format!("- **Warning flags:** {}\n\n", flags.len()));

    md.push_str("## Warnings\n\n");
    if warnings.is_empty() {
        md.push_str("No warning flags.\n\n");
    } else {
        for w in warnings {
            md.push_str(&format!("- {w}\n"));
        }
        md.push('\n');
    }

    md.push_str("## Per-layer coverage\n\n");
    md.push_str("| PnP layer | Ref layer | View | PnP Z (mm) | Ref Z (mm) | ΔZ (mm) | IoU % | PnP-only % | Orca-only % | PNG |\n");
    md.push_str("|---:|---:|---|---:|---:|---:|---:|---:|---:|---|\n");
    for row in layer_rows {
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {:.2} | {:.2} | {:.2} | `{}` |\n",
            row["pnp_layer_index"],
            row["ref_layer_index"],
            row["view"].as_str().unwrap_or(""),
            fmt_f64_opt(row["pnp_z_mm"].as_f64(), 3),
            fmt_f64_opt(row["ref_z_mm"].as_f64(), 3),
            fmt_f64_opt(row["delta_z_mm"].as_f64(), 3),
            row["coverage_iou_pct"].as_f64().unwrap_or(0.0),
            row["pnp_only_pct"].as_f64().unwrap_or(0.0),
            row["orca_only_pct"].as_f64().unwrap_or(0.0),
            row["png_path"].as_str().unwrap_or(""),
        ));
    }
    md.push('\n');

    md.push_str("## Per-role parity (whole file)\n\n");
    md.push_str("| Role | PnP moves | Orca moves | Move ratio | PnP filament (mm) | Orca filament (mm) | Filament ratio | PnP volume (mm³) | Orca volume (mm³) | Volume ratio | Warning |\n");
    md.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|\n");
    for row in role_rows {
        md.push_str(&format!(
            "| {} | {} | {} | {} | {:.3} | {:.3} | {} | {:.4} | {:.4} | {} | {} |\n",
            row["role"].as_str().unwrap_or(""),
            row["pnp_move_count"],
            row["ref_move_count"],
            ratio_label(row["move_count_ratio"].as_f64()),
            row["pnp_filament_length_mm"].as_f64().unwrap_or(0.0),
            row["ref_filament_length_mm"].as_f64().unwrap_or(0.0),
            ratio_label(row["filament_length_ratio"].as_f64()),
            row["pnp_volume_mm3"].as_f64().unwrap_or(0.0),
            row["ref_volume_mm3"].as_f64().unwrap_or(0.0),
            ratio_label(row["volume_ratio"].as_f64()),
            if row["warning"].as_bool().unwrap_or(false) {
                "⚠"
            } else {
                ""
            },
        ));
    }
    md.push('\n');
    md.push_str(&format!(
        "**Totals:** PnP {} moves / {:.3} mm filament / {:.4} mm³; Orca {} moves / {:.3} mm filament / {:.4} mm³.\n",
        totals["pnp_move_count"],
        totals["pnp_filament_length_mm"].as_f64().unwrap_or(0.0),
        totals["pnp_volume_mm3"].as_f64().unwrap_or(0.0),
        totals["ref_move_count"],
        totals["ref_filament_length_mm"].as_f64().unwrap_or(0.0),
        totals["ref_volume_mm3"].as_f64().unwrap_or(0.0),
    ));
    md
}

fn read_model(path: &std::path::Path, opts: &ModelBuildOptions) -> Result<V2Model, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let model = V2Model::build(&text, opts);
    if !model
        .layers
        .iter()
        .any(|l| l.segments.iter().any(|s| s.is_extrusion))
    {
        return Err(format!(
            "{}: no extruding moves found; nothing to compare",
            path.display()
        ));
    }
    Ok(model)
}

pub fn run_compare_cli(args: CompareArgs) -> Result<PathBuf, String> {
    let color_by = V2ColorBy::parse(&args.color_by)?;
    let camera_preset = CameraPreset::parse(&args.camera)?;
    let views = parse_compare_views(
        &args.views,
        args.slice_x.as_deref(),
        args.slice_y.as_deref(),
    )?;
    if !(100..=2048).contains(&args.panel_size) {
        return Err(format!(
            "--panel-size must be between 100 and 2048, got {}",
            args.panel_size
        ));
    }
    if !(args.z_scale.is_finite() && args.z_scale > 0.0) {
        return Err(format!(
            "--z-scale must be positive and finite, got {}",
            args.z_scale
        ));
    }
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
    let selected = match args.layers.as_deref() {
        Some(spec) => parse_layer_spec(spec)?,
        None => None,
    };
    let build_opts = ModelBuildOptions {
        layer_height_override_mm: args.layer_height,
        line_width_fallback_mm: args.line_width.unwrap_or(DEFAULT_LINE_WIDTH_MM),
    };
    let pnp = read_model(&args.pnp, &build_opts)?;
    let reference = read_model(&args.ref_, &build_opts)?;

    if let Some(set) = &selected {
        let missing: Vec<String> = set
            .iter()
            .filter(|idx| pnp.layer_position(**idx).is_none())
            .map(|idx| idx.to_string())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "requested layer(s) not present in {}: {}",
                args.pnp.display(),
                missing.join(", ")
            ));
        }
    }

    let (pairs, mut warnings) =
        align_layers(&pnp, &reference, selected.as_ref(), args.align_by_index);
    if pairs.is_empty() {
        return Err(format!(
            "no layers matched between {} and {} (selection/alignment produced zero pairs)",
            args.pnp.display(),
            args.ref_.display()
        ));
    }

    // XY centroid alignment on extrusion bounds; raw shift reported in mm.
    let pnp_bounds = pnp.effective_bounds(true);
    let ref_bounds = reference.effective_bounds(true);
    let pnp_centroid = pnp_bounds.centroid();
    let ref_centroid = ref_bounds.centroid();
    let raw_shift = [
        pnp_centroid[0] - ref_centroid[0],
        pnp_centroid[1] - ref_centroid[1],
    ];
    let pnp_shift = [-raw_shift[0], -raw_shift[1]];
    let aligned_pnp_bounds = pnp_bounds.shift(pnp_shift[0], pnp_shift[1]);
    let shared_bounds = aligned_pnp_bounds.union(ref_bounds);
    let shared_viewport = shared_bounds.to_viewport_with_margin();

    let z_scale = args.z_scale;
    let z_max = pnp.z_max_mm.max(reference.z_max_mm).max(0.0);
    let camera = IsoCamera::new(
        camera_preset,
        shared_bounds,
        z_max * z_scale,
        args.panel_size,
        args.panel_size,
    );
    let params = RenderParams {
        color_by,
        show_travels: args.show_travels,
        ghost_prev_layer: args.ghost_prev_layer,
    };

    let cross_specs: Vec<Option<CrossSectionSpec>> = views
        .iter()
        .map(|v| match v {
            CompareView::CrossSection(plane) => {
                let slice_arg = match plane {
                    CrossSectionPlane::Xz => args.slice_y.as_deref(),
                    CrossSectionPlane::Yz => args.slice_x.as_deref(),
                };
                CrossSectionSpec::resolve(*plane, slice_arg, shared_bounds, args.slab_thickness)
                    .map(Some)
            }
            _ => Ok(None),
        })
        .collect::<Result<Vec<_>, _>>()?;

    fs::create_dir_all(&args.out)
        .map_err(|e| format!("failed to create {}: {e}", args.out.display()))?;

    let mut layer_rows: Vec<Value> = Vec::new();
    let mut layer_warning_flags: Vec<Value> = Vec::new();
    let panel_size = args.panel_size;

    for pair in &pairs {
        let pnp_layer = &pnp.layers[pair.pnp_pos];
        let ref_layer = &reference.layers[pair.ref_pos];
        for (view, cross_spec) in views.iter().zip(cross_specs.iter()) {
            let (pnp_buf, ref_buf) = match view {
                CompareView::ShadedBeads => {
                    let a = render_shaded_beads_layer(
                        &pnp,
                        pair.pnp_pos,
                        shared_viewport,
                        panel_size,
                        panel_size,
                        &params,
                        pnp_shift,
                    );
                    let b = render_shaded_beads_layer(
                        &reference,
                        pair.ref_pos,
                        shared_viewport,
                        panel_size,
                        panel_size,
                        &params,
                        [0.0, 0.0],
                    );
                    (a, b)
                }
                CompareView::Isometric3d => {
                    let pnp_filter = LayerFilter::up_to(pnp_layer.index);
                    let ref_filter = LayerFilter::up_to(ref_layer.index);
                    let a =
                        render_isometric(&pnp, &pnp_filter, &camera, z_scale, &params, pnp_shift);
                    let b = render_isometric(
                        &reference,
                        &ref_filter,
                        &camera,
                        z_scale,
                        &params,
                        [0.0, 0.0],
                    );
                    (a, b)
                }
                CompareView::CrossSection(_) => {
                    let spec = cross_spec.expect("cross-section view has a resolved spec");
                    let (h_min, h_max) = match spec.plane {
                        CrossSectionPlane::Xz => (shared_bounds.min_x, shared_bounds.max_x),
                        CrossSectionPlane::Yz => (shared_bounds.min_y, shared_bounds.max_y),
                    };
                    let pnp_filter = LayerFilter::up_to(pnp_layer.index);
                    let ref_filter = LayerFilter::up_to(ref_layer.index);
                    let a = render_cross_section(
                        &pnp,
                        spec,
                        &pnp_filter,
                        (h_min, h_max),
                        (0.0, z_max),
                        panel_size,
                        panel_size,
                        &params,
                        pnp_shift,
                    );
                    let b = render_cross_section(
                        &reference,
                        spec,
                        &ref_filter,
                        (h_min, h_max),
                        (0.0, z_max),
                        panel_size,
                        panel_size,
                        &params,
                        [0.0, 0.0],
                    );
                    (a, b)
                }
            };

            let stats = coverage_stats(&pnp_buf.mask, &ref_buf.mask);
            let diff_rgb = diff_panel(panel_size, panel_size, &pnp_buf.mask, &ref_buf.mask);
            let delta_z = pair.delta_z_mm;
            let header_line = format!(
                "LAYER {} (REF {})  Z {}/{}MM  DZ {}MM  XY SHIFT ({:+.2},{:+.2})MM  IOU {:.1}%  PNP-ONLY {:.1}%  ORCA-ONLY {:.1}%",
                pair.pnp_index,
                pair.ref_index,
                fmt_f64_opt(pair.pnp_z, 2),
                fmt_f64_opt(pair.ref_z, 2),
                match delta_z {
                    Some(d) => format!("{d:+.2}"),
                    None => "N/A".to_string(),
                },
                raw_shift[0],
                raw_shift[1],
                stats.iou * 100.0,
                stats.pnp_only_pct,
                stats.orca_only_pct,
            );
            let compact_header = format!(
                "L{} Z{} IOU {:.1}% PNP-ONLY {:.1}% ORCA-ONLY {:.1}%",
                pair.pnp_index,
                fmt_f64_opt(pair.pnp_z, 2),
                stats.iou * 100.0,
                stats.pnp_only_pct,
                stats.orca_only_pct,
            );
            let png_bytes = composite_panel_png(
                &pnp_buf.rgb,
                &ref_buf.rgb,
                &diff_rgb,
                panel_size,
                &header_line,
                &compact_header,
            );
            let filename = if views.len() == 1 && *view == CompareView::ShadedBeads {
                format!("layer_{}_compare.png", pair.pnp_index)
            } else {
                format!("layer_{}_{}_compare.png", pair.pnp_index, view.token())
            };
            fs::write(args.out.join(&filename), png_bytes)
                .map_err(|e| format!("failed to write {filename}: {e}"))?;

            if stats.orca_only_pct > UNCOVERED_GAP_WARN_PCT {
                let message = format!(
                    "layer {} (ref {}) {}: uncovered gap (Orca-only) {:.2}% exceeds {:.1}%",
                    pair.pnp_index,
                    pair.ref_index,
                    view.label(),
                    stats.orca_only_pct,
                    UNCOVERED_GAP_WARN_PCT
                );
                warnings.push(message);
                layer_warning_flags.push(json!({
                    "pnp_layer_index": pair.pnp_index,
                    "ref_layer_index": pair.ref_index,
                    "view": view.token(),
                    "metric": "uncovered_gap_pct",
                    "value": round3(stats.orca_only_pct),
                    "threshold": UNCOVERED_GAP_WARN_PCT,
                }));
            }

            layer_rows.push(json!({
                "pnp_layer_index": pair.pnp_index,
                "ref_layer_index": pair.ref_index,
                "view": view.token(),
                "view_label": view.label(),
                "pnp_z_mm": pair.pnp_z.map(round6),
                "ref_z_mm": pair.ref_z.map(round6),
                "delta_z_mm": delta_z.map(round6),
                "coverage_iou": round6(stats.iou),
                "coverage_iou_pct": round3(stats.iou * 100.0),
                "matched_pct": round3(stats.matched_pct),
                "pnp_only_pct": round3(stats.pnp_only_pct),
                "orca_only_pct": round3(stats.orca_only_pct),
                "matched_px": stats.matched_px,
                "pnp_only_px": stats.pnp_only_px,
                "orca_only_px": stats.orca_only_px,
                "union_px": stats.union_px,
                "png_path": filename,
            }));
        }
    }

    let (role_rows, mut role_flags, role_warnings, totals) = build_role_parity(&pnp, &reference);
    warnings.extend(role_warnings);
    let mut all_flags = layer_warning_flags;
    all_flags.append(&mut role_flags);

    let alignment_mode = if args.align_by_index {
        "by_index"
    } else {
        "nearest_z"
    };
    let summary = json!({
        "schema_version": "2.0.0",
        "tool": "pnp-cli visual-debug compare",
        "pnp": args.pnp.display().to_string(),
        "ref": args.ref_.display().to_string(),
        "views": views.iter().map(|v| v.label()).collect::<Vec<_>>(),
        "alignment": {
            "mode": alignment_mode,
            "raw_xy_shift_mm": { "dx": round6(raw_shift[0]), "dy": round6(raw_shift[1]) },
            "applied_to_pnp_mm": { "dx": round6(pnp_shift[0]), "dy": round6(pnp_shift[1]) },
            "xy_method": "shared_xy_bbox_centroid",
            "shared_bounds_mm": {
                "min_x": round6(shared_bounds.min_x),
                "min_y": round6(shared_bounds.min_y),
                "max_x": round6(shared_bounds.max_x),
                "max_y": round6(shared_bounds.max_y),
            },
        },
        "thresholds": {
            "role_divergence_factor": ROLE_DIVERGENCE_WARN_FACTOR,
            "uncovered_gap_pct": UNCOVERED_GAP_WARN_PCT,
        },
        "layers": layer_rows,
        "roles": role_rows,
        "totals": totals,
        "warning_flags": all_flags,
        "warnings": warnings,
    });

    let json_path = args.out.join("compare_summary.json");
    let json_bytes = serde_json::to_vec_pretty(&summary)
        .map_err(|e| format!("failed to serialize compare summary: {e}"))?;
    fs::write(&json_path, json_bytes)
        .map_err(|e| format!("failed to write {}: {e}", json_path.display()))?;

    let md = write_summary_markdown(
        &args,
        alignment_mode,
        raw_shift,
        pnp_shift,
        &views,
        &layer_rows,
        &role_rows,
        &totals,
        &warnings,
        &all_flags,
    );
    let md_path = args.out.join("compare_summary.md");
    fs::write(&md_path, md).map_err(|e| format!("failed to write {}: {e}", md_path.display()))?;

    Ok(json_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_metrics_flags_divergence_in_both_directions_and_missing_roles() {
        assert_eq!(ratio_metrics(10.0, 10.0), (Some(1.0), Some(1.0), false));
        assert_eq!(ratio_metrics(20.0, 10.0), (Some(2.0), Some(2.0), false));
        let (r, d, warn) = ratio_metrics(21.0, 10.0);
        assert!(warn);
        assert!((r.unwrap() - 2.1).abs() < 1e-9);
        assert!((d.unwrap() - 2.1).abs() < 1e-9);
        let (_, _, warn_low) = ratio_metrics(4.0, 10.0);
        assert!(warn_low, "0.4x is a >2x divergence in the other direction");
        let (r_none, d_none, warn_missing) = ratio_metrics(5.0, 0.0);
        assert_eq!(r_none, None);
        assert_eq!(d_none, None);
        assert!(warn_missing);
        let (r_zero, d_zero, warn_ref_only) = ratio_metrics(0.0, 5.0);
        assert_eq!(r_zero, Some(0.0));
        assert_eq!(d_zero, None);
        assert!(warn_ref_only);
    }

    #[test]
    fn coverage_stats_counts_matched_pnp_only_and_orca_only() {
        let pnp = [1, 1, 0, 0, 1];
        let ref_mask = [1, 0, 1, 0, 1];
        let stats = coverage_stats(&pnp, &ref_mask);
        assert_eq!(stats.matched_px, 2);
        assert_eq!(stats.pnp_only_px, 1);
        assert_eq!(stats.orca_only_px, 1);
        assert_eq!(stats.union_px, 4);
        assert!((stats.iou - 0.5).abs() < 1e-12);
        assert!((stats.pnp_only_pct - 25.0).abs() < 1e-9);
        assert!((stats.orca_only_pct - 25.0).abs() < 1e-9);
        let empty = coverage_stats(&[0, 0], &[0, 0]);
        assert_eq!(empty.union_px, 0);
        assert_eq!(empty.iou, 1.0);
    }

    #[test]
    fn diff_panel_uses_distinct_matched_pnp_only_and_orca_only_colors() {
        let rgb = diff_panel(3, 1, &[1, 1, 0], &[1, 0, 1]);
        assert_eq!(&rgb[0..3], &DIFF_MATCHED);
        assert_eq!(&rgb[3..6], &DIFF_PNP_ONLY);
        assert_eq!(&rgb[6..9], &DIFF_ORCA_ONLY);
    }

    #[test]
    fn compare_views_parser_handles_lists_all_and_cross_plane_selection() {
        let v = parse_compare_views("shaded_beads,isometric_3d,cross_section", None, Some("mid"))
            .unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], CompareView::ShadedBeads);
        assert_eq!(v[1], CompareView::Isometric3d);
        assert_eq!(v[2], CompareView::CrossSection(CrossSectionPlane::Xz));
        let v2 = parse_compare_views("cross_section", Some("12.5"), None).unwrap();
        assert_eq!(v2, vec![CompareView::CrossSection(CrossSectionPlane::Yz)]);
        let all = parse_compare_views("all", None, None).unwrap();
        assert_eq!(all.len(), 3);
        assert!(parse_compare_views("nope", None, None).is_err());
        assert!(parse_compare_views("all", Some("1"), Some("2")).is_err());
    }
}
