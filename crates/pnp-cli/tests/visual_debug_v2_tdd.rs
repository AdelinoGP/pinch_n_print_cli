//! Visual Debugger v2 (Track A) — integration tests driving the real
//! `pnp_cli visual-debug render|compare` CLI and the public v2 library
//! surface.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use pnp_cli::visual_debug_v2::{
    bead_width_mm, ModelBuildOptions, RenderParams, V2ColorBy, V2Model, BACKGROUND,
};
use serde_json::Value;
use tempfile::TempDir;

// ─────────────────────────────── fixtures ─────────────────────────────────

/// One 2.85 mm-diameter file with `;HEIGHT:` on layer 0 and a `;Z:` delta on
/// layer 1. Hand-derived widths:
/// - layer 0 (h=0.2): A = 0.1·π·1.425²/10 = 0.063793963; w = A/0.2 +
///   0.2·(1−π/4) = 0.361890196 mm.
/// - layer 1 (h=0.3): w = A/0.3 + 0.3·(1−π/4) = 0.277027104 mm.
const MODEL_PARSE_GCODE: &str = "\
; filament_diameter: 2.85
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.1 F1200
;LAYER_CHANGE
;Z:0.5
;TYPE:Inner wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.1 F1200
";

/// A single wide bead: ΔE=1.0 over 10 mm at h=0.2, d=1.75 gives
/// w = 1.245561305 mm — wide enough for a multi-pixel cylindrical gradient.
const WIDE_BEAD_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E1.0 F1200
";

/// Two layers: layer 0 carries two lines (T0 Outer wall at Y=0, T1 Sparse
/// infill at Y=5); layer 1 carries one line at Y=10 with a travel move.
const TWO_LINE_TWO_LAYER_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
T0
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.2 F1200
T1
;TYPE:Sparse infill
G1 X0 Y5 F3000
G1 X10 Y5 E0.2 F4800
;LAYER_CHANGE
;Z:0.4
;HEIGHT:0.2
T0
;TYPE:Outer wall
G1 X0 Y10 F3000
G1 X10 Y10 E0.2 F1200
";

/// Three layers of short X walls at Y=0; layer 0 additionally has a wall at
/// Y=2. Used to prove slab filtering: slice-y=0 hits the Y=0 stack,
/// slice-y=2 only the single Y=2 bar, slice-y=1 hits nothing.
const CROSS_SECTION_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X2 Y0 E0.2 F1200
G1 X0 Y2 F3000
G1 X2 Y2 E0.2 F1200
;LAYER_CHANGE
;Z:0.4
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X2 Y0 E0.2 F1200
;LAYER_CHANGE
;Z:0.6
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X2 Y0 E0.2 F1200
";

/// Three stacked layers of the same 6 mm line, for isometric cutaway and
/// z-scale tests.
const ISOMETRIC_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X6 Y0 E0.2 F1200
;LAYER_CHANGE
;Z:0.4
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X6 Y0 E0.2 F1200
;LAYER_CHANGE
;Z:0.6
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X6 Y0 E0.2 F1200
";

/// Two-layer L-shaped walls (2 extrusion moves per layer).
const COMPARE_SQUARE_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.4 F1200
G1 X10 Y10 E0.4 F1200
;LAYER_CHANGE
;Z:0.4
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.4 F1200
G1 X10 Y10 E0.4 F1200
";

/// The same two-layer L translated by (+10, +4) mm.
const COMPARE_SQUARE_SHIFTED_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X10 Y4 F3000
G1 X20 Y4 E0.4 F1200
G1 X20 Y14 E0.4 F1200
;LAYER_CHANGE
;Z:0.4
;HEIGHT:0.2
;TYPE:Outer wall
G1 X10 Y4 F3000
G1 X20 Y4 E0.4 F1200
G1 X20 Y14 E0.4 F1200
";

/// Z-alignment pair: PnP layers at Z 0.2/0.5; ref layers at Z 0.5/0.8.
const COMPARE_Z_PNP_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X5 Y0 E0.2 F1200
;LAYER_CHANGE
;Z:0.5
;HEIGHT:0.3
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X5 Y0 E0.2 F1200
";
const COMPARE_Z_REF_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.5
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X5 Y0 E0.2 F1200
;LAYER_CHANGE
;Z:0.8
;HEIGHT:0.3
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X5 Y0 E0.2 F1200
";

/// Divergent role counts: PnP has 1 Outer wall move, ref has 5 (5× divergence,
/// flagged by the > 2.0× rule).
const COMPARE_DIVERGENT_PNP_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X5 Y0 E0.1 F1200
";
const COMPARE_DIVERGENT_REF_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X5 Y0 E0.1 F1200
G1 X0 Y1 F3000
G1 X5 Y1 E0.1 F1200
G1 X0 Y2 F3000
G1 X5 Y2 E0.1 F1200
G1 X0 Y3 F3000
G1 X5 Y3 E0.1 F1200
G1 X0 Y4 F3000
G1 X5 Y4 E0.1 F1200
";

/// Coverage-gap pair: PnP covers only X0..2 of the reference's X0..10 wall.
const COMPARE_GAP_PNP_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X2 Y0 E0.1 F1200
";
const COMPARE_GAP_REF_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;Z:0.2
;HEIGHT:0.2
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.5 F1200
";

/// No Z, no HEIGHT: layer height is unknown, so width must fall back.
const NO_HEIGHT_GCODE: &str = "\
; filament_diameter: 1.75
M83
;LAYER_CHANGE
;TYPE:Outer wall
G1 X0 Y0 F3000
G1 X10 Y0 E0.2 F1200
";

// ─────────────────────────────── helpers ──────────────────────────────────

fn write_fixture(dir: &Path, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).expect("write fixture");
    path
}

fn run_visual_debug(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_pnp_cli"))
        .arg("visual-debug")
        .args(args)
        .output()
        .expect("pnp_cli must launch")
}

fn run_ok(args: &[&str]) -> String {
    let out = run_visual_debug(args);
    assert!(
        out.status.success(),
        "visual-debug {:?} failed (status {:?}):\nstdout: {}\nstderr: {}",
        args,
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn decode_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let bytes = fs::read(path).expect("read PNG");
    assert_eq!(
        &bytes[..8],
        &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
        "{} is not a PNG",
        path.display()
    );
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("PNG header decodes");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("known buffer size")];
    let info = reader.next_frame(&mut buf).expect("PNG frame decodes");
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

fn pixel(rgb: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let idx = (y as usize * width as usize + x as usize) * 3;
    [rgb[idx], rgb[idx + 1], rgb[idx + 2]]
}

fn non_background_pixels(rgb: &[u8]) -> usize {
    rgb.chunks_exact(3).filter(|px| *px != BACKGROUND).count()
}

fn distinct_colors(rgb: &[u8]) -> usize {
    let mut set = std::collections::BTreeSet::new();
    for px in rgb.chunks_exact(3) {
        set.insert([px[0], px[1], px[2]]);
    }
    set.len()
}

fn contains_color(rgb: &[u8], color: [u8; 3]) -> bool {
    rgb.chunks_exact(3).any(|px| px == color)
}

fn luminance(px: [u8; 3]) -> f64 {
    0.299 * f64::from(px[0]) + 0.587 * f64::from(px[1]) + 0.114 * f64::from(px[2])
}

struct NonBgBBox {
    count: usize,
    min_y: u32,
    max_y: u32,
}

fn non_bg_bbox(rgb: &[u8], width: u32, height: u32) -> NonBgBBox {
    let mut count = 0usize;
    let mut min_y = u32::MAX;
    let mut max_y = 0u32;
    for y in 0..height {
        for x in 0..width {
            if pixel(rgb, width, x, y) != BACKGROUND {
                count += 1;
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    NonBgBBox {
        count,
        min_y,
        max_y,
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("json exists")).expect("valid JSON")
}

fn render_args<'a>(input: &'a str, out: &'a str, extra: &'a [&'a str]) -> Vec<&'a str> {
    let mut args = vec!["render", "--input", input, "--out", out];
    args.extend_from_slice(extra);
    args
}

// ─────────────────────── model / width derivation ─────────────────────────

#[test]
fn model_derives_width_from_flow_colon_diameter_and_height_markers() {
    let model = V2Model::build(MODEL_PARSE_GCODE, &ModelBuildOptions::default());
    assert_eq!(model.filament_diameters_mm, vec![2.85]);
    assert_eq!(model.layers.len(), 2);
    assert_eq!(model.layers[0].height_mm, 0.2);
    assert_eq!(model.layers[1].height_mm, 0.3);
    let seg0 = model.layers[0]
        .segments
        .iter()
        .find(|s| s.is_extrusion)
        .expect("layer 0 extrusion");
    let seg1 = model.layers[1]
        .segments
        .iter()
        .find(|s| s.is_extrusion)
        .expect("layer 1 extrusion");
    assert!(
        (seg0.width_mm - 0.361_890_196).abs() < 1e-6,
        "hand-derived layer-0 width 0.361890196, got {}",
        seg0.width_mm
    );
    assert!(
        (seg1.width_mm - 0.277_027_104).abs() < 1e-6,
        "hand-derived layer-1 width 0.277027104, got {}",
        seg1.width_mm
    );
    // A wrong diameter (1.75 default) would give 0.163184 instead of 0.36189.
    assert!((seg0.width_mm - 0.163_184_461).abs() > 0.1);
}

#[test]
fn width_falls_back_to_line_width_when_height_unknown() {
    let model = V2Model::build(NO_HEIGHT_GCODE, &ModelBuildOptions::default());
    assert_eq!(model.layers[0].height_mm, 0.0);
    let seg = model.layers[0]
        .segments
        .iter()
        .find(|s| s.is_extrusion)
        .expect("extrusion");
    assert_eq!(seg.width_mm, 0.4);
    let custom = ModelBuildOptions {
        line_width_fallback_mm: 0.65,
        ..Default::default()
    };
    let model2 = V2Model::build(NO_HEIGHT_GCODE, &custom);
    let seg2 = model2.layers[0]
        .segments
        .iter()
        .find(|s| s.is_extrusion)
        .expect("extrusion");
    assert_eq!(seg2.width_mm, 0.65);
    assert_eq!(bead_width_mm(0.0, 10.0, 0.2, 1.75, 0.65), 0.65);
}

#[test]
fn model_records_modal_feedrate_per_segment() {
    let model = V2Model::build(TWO_LINE_TWO_LAYER_GCODE, &ModelBuildOptions::default());
    let layer0 = &model.layers[0];
    let ext: Vec<&pnp_cli::visual_debug_v2::BeadSegment> =
        layer0.segments.iter().filter(|s| s.is_extrusion).collect();
    assert_eq!(ext.len(), 2);
    assert_eq!(ext[0].feedrate_mm_s, Some(20.0));
    assert_eq!(ext[1].feedrate_mm_s, Some(80.0));
}

// ───────────────────────────── shaded_beads ───────────────────────────────

#[test]
fn shaded_beads_is_deterministic_non_flat_and_uses_dark_slate_background() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture(tmp.path(), "wide.gcode", WIDE_BEAD_GCODE);
    let input_s = input.to_str().unwrap();
    let out_a = tmp.path().join("a");
    let out_b = tmp.path().join("b");
    let out_a_s = out_a.to_str().unwrap();
    let out_b_s = out_b.to_str().unwrap();
    run_ok(&render_args(
        input_s,
        out_a_s,
        &["--view", "shaded_beads", "--layers", "0", "--size", "192"],
    ));
    run_ok(&render_args(
        input_s,
        out_b_s,
        &["--view", "shaded_beads", "--layers", "0", "--size", "192"],
    ));
    let png_a = out_a.join("shaded_beads_layer_0.png");
    let png_b = out_b.join("shaded_beads_layer_0.png");
    let bytes_a = fs::read(&png_a).expect("png a");
    let bytes_b = fs::read(&png_b).expect("png b");
    assert_eq!(
        bytes_a, bytes_b,
        "two independent runs must be byte-identical"
    );

    let (w, h, rgb) = decode_png(&png_a);
    assert_eq!((w, h), (192, 192));
    assert_eq!(pixel(&rgb, w, 0, 0), BACKGROUND, "corner is #1e222a");
    assert!(
        non_background_pixels(&rgb) > 500,
        "bead must render visibly"
    );

    // A cylindrical capsule is bright along the centerline and dark at the
    // edges: scan a middle column across the horizontal bead and require a
    // genuine luminance gradient.
    let mut column_lums = Vec::new();
    let mid_x = w / 2;
    for y in 0..h {
        let px = pixel(&rgb, w, mid_x, y);
        if px != BACKGROUND {
            column_lums.push(luminance(px));
        }
    }
    assert!(
        column_lums.len() >= 6,
        "wide bead should span several pixels, got {}",
        column_lums.len()
    );
    let max_lum = column_lums.iter().cloned().fold(f64::MIN, f64::max);
    let min_lum = column_lums.iter().cloned().fold(f64::MAX, f64::min);
    assert!(
        max_lum - min_lum > 25.0,
        "capsule shading must not be flat: min {min_lum}, max {max_lum}"
    );
    assert!(
        distinct_colors(&rgb) > 12,
        "shaded bead + antialiasing should produce many tones, got {}",
        distinct_colors(&rgb)
    );
    let summary = read_json(&out_a.join("render_summary.json"));
    assert_eq!(summary["view"], "shaded_beads");
    assert_eq!(summary["images"][0]["layer_index"], 0);
}

#[test]
fn ghost_prev_layer_and_show_travels_change_output_only_when_applicable() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture(tmp.path(), "two.gcode", TWO_LINE_TWO_LAYER_GCODE);
    let input_s = input.to_str().unwrap();
    let render = |name: &str, extra: &[&str]| -> Vec<u8> {
        let out = tmp.path().join(name);
        let out_s = out.to_str().unwrap();
        run_ok(&render_args(input_s, out_s, extra));
        fs::read(out.join("shaded_beads_layer_1.png")).expect("layer 1 png")
    };
    let plain = render("plain", &["--layers", "1", "--size", "160"]);
    let ghost = render(
        "ghost",
        &["--layers", "1", "--size", "160", "--ghost-prev-layer"],
    );
    let travel = render(
        "travel",
        &["--layers", "1", "--size", "160", "--show-travels"],
    );
    assert_ne!(
        plain, ghost,
        "--ghost-prev-layer must change a non-first layer"
    );
    assert_ne!(plain, travel, "--show-travels must overlay the travel move");
    let (w, h, plain_rgb) = decode_png(&tmp.path().join("plain/shaded_beads_layer_1.png"));
    let (_, _, ghost_rgb) = decode_png(&tmp.path().join("ghost/shaded_beads_layer_1.png"));
    assert!(
        non_background_pixels(&ghost_rgb) > non_background_pixels(&plain_rgb),
        "ghost layer must add visible pixels underneath ({w}x{h})"
    );

    // Layer 0 has no previous layer: ghost flag must be a no-op there.
    let layer0 = |name: &str, extra: &[&str]| -> Vec<u8> {
        let out = tmp.path().join(name);
        let out_s = out.to_str().unwrap();
        run_ok(&render_args(input_s, out_s, extra));
        fs::read(out.join("shaded_beads_layer_0.png")).expect("layer 0 png")
    };
    let l0_plain = layer0("l0_plain", &["--layers", "0", "--size", "128"]);
    let l0_ghost = layer0(
        "l0_ghost",
        &["--layers", "0", "--size", "128", "--ghost-prev-layer"],
    );
    assert_eq!(l0_plain, l0_ghost, "layer 0 has no layer -1 to ghost");
}

#[test]
fn layer_height_override_changes_flow_derived_width() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture(tmp.path(), "wide.gcode", WIDE_BEAD_GCODE);
    let input_s = input.to_str().unwrap();
    let out_default = tmp.path().join("default");
    let out_override = tmp.path().join("override");
    run_ok(&render_args(
        input_s,
        out_default.to_str().unwrap(),
        &["--layers", "0", "--size", "192"],
    ));
    run_ok(&render_args(
        input_s,
        out_override.to_str().unwrap(),
        &["--layers", "0", "--size", "192", "--layer-height", "0.4"],
    ));
    let a = fs::read(out_default.join("shaded_beads_layer_0.png")).unwrap();
    let b = fs::read(out_override.join("shaded_beads_layer_0.png")).unwrap();
    assert_ne!(
        a, b,
        "--layer-height 0.4 must change derived width vs ;HEIGHT:0.2"
    );
    let (_, _, rgb_default) = decode_png(&out_default.join("shaded_beads_layer_0.png"));
    let (_, _, rgb_override) = decode_png(&out_override.join("shaded_beads_layer_0.png"));
    assert!(
        non_background_pixels(&rgb_override) < non_background_pixels(&rgb_default),
        "h=0.4 yields a narrower derived bead than h=0.2 for the same ΔE"
    );
}

#[test]
fn color_by_palettes_role_speed_width_tool_differ_and_heatmaps_draw_legends() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture(tmp.path(), "two.gcode", TWO_LINE_TWO_LAYER_GCODE);
    let input_s = input.to_str().unwrap();
    let mut outputs = Vec::new();
    for mode in ["role", "speed", "width", "tool"] {
        let out = tmp.path().join(mode);
        run_ok(&render_args(
            input_s,
            out.to_str().unwrap(),
            &["--layers", "0", "--size", "192", "--color-by", mode],
        ));
        let bytes = fs::read(out.join("shaded_beads_layer_0.png")).expect("png");
        let summary = read_json(&out.join("render_summary.json"));
        assert_eq!(summary["color_by"], mode);
        outputs.push((mode, out, bytes));
    }
    for i in 0..outputs.len() {
        for j in (i + 1)..outputs.len() {
            assert_ne!(
                outputs[i].2, outputs[j].2,
                "color_by {} and {} must produce different images",
                outputs[i].0, outputs[j].0
            );
        }
    }
    let (_, _, speed_rgb) = decode_png(&outputs[1].1.join("shaded_beads_layer_0.png"));
    assert!(
        contains_color(&speed_rgb, [24, 48, 224]) && contains_color(&speed_rgb, [238, 48, 36]),
        "speed palette must include its full blue→red legend bar"
    );
    let speed_summary = read_json(&outputs[1].1.join("render_summary.json"));
    assert_eq!(speed_summary["legend"]["title"], "speed_mm_s");
    let (_, _, width_rgb) = decode_png(&outputs[2].1.join("shaded_beads_layer_0.png"));
    assert!(
        contains_color(&width_rgb, [58, 32, 130]) && contains_color(&width_rgb, [255, 232, 120]),
        "width palette must include its full legend bar"
    );
    let width_summary = read_json(&outputs[2].1.join("render_summary.json"));
    assert_eq!(width_summary["legend"]["title"], "bead_width_mm");
}

#[test]
fn library_renderer_colors_beads_by_role_tool_and_speed() {
    let model = V2Model::build(TWO_LINE_TWO_LAYER_GCODE, &ModelBuildOptions::default());
    let viewport = model.effective_bounds(true).to_viewport_with_margin();
    let projector = slicer_runtime::Projector::new(viewport, 128, 128);
    let probe = |color_by: V2ColorBy, x_mm: f64, y_mm: f64| -> [u8; 3] {
        let params = RenderParams {
            color_by,
            ..Default::default()
        };
        let buf = pnp_cli::visual_debug_v2::render_shaded_beads_layer(
            &model,
            0,
            viewport,
            128,
            128,
            &params,
            [0.0, 0.0],
        );
        let (cx, cy) = projector.project(x_mm, y_mm);
        let mut best = BACKGROUND;
        let mut best_lum = -1.0;
        for dy in -2..=2_i64 {
            for dx in -2..=2_i64 {
                let px = (cx.round() as i64 + dx).clamp(0, 127) as u32;
                let py = (cy.round() as i64 + dy).clamp(0, 127) as u32;
                let p = pixel(&buf.rgb, 128, px, py);
                let l = luminance(p);
                if l > best_lum {
                    best_lum = l;
                    best = p;
                }
            }
        }
        best
    };
    let outer_role = probe(V2ColorBy::Role, 5.0, 0.0);
    let sparse_role = probe(V2ColorBy::Role, 5.0, 5.0);
    assert!(
        outer_role[0] > outer_role[2],
        "outer wall should be warm orange"
    );
    assert!(
        sparse_role[0] > sparse_role[2],
        "sparse infill should be maroon"
    );
    assert_ne!(outer_role, sparse_role);

    let t0 = probe(V2ColorBy::Tool, 5.0, 0.0);
    let t1 = probe(V2ColorBy::Tool, 5.0, 5.0);
    assert!(t0[2] > t0[0], "T0 palette is blue-dominant, got {t0:?}");
    assert!(t1[0] > t1[2], "T1 palette is orange-dominant, got {t1:?}");

    let slow = probe(V2ColorBy::Speed, 5.0, 0.0);
    let fast = probe(V2ColorBy::Speed, 5.0, 5.0);
    assert_ne!(
        slow, fast,
        "20 mm/s and 80 mm/s must map to different heatmap colors"
    );
}

// ───────────────────────────── cross_section ──────────────────────────────

#[test]
fn cross_section_slab_filters_geometry_and_supports_xz_and_yz() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture(tmp.path(), "cross.gcode", CROSS_SECTION_GCODE);
    let input_s = input.to_str().unwrap();

    let render_xz = |name: &str, slice: &str| -> (u32, u32, Vec<u8>) {
        let out = tmp.path().join(name);
        run_ok(&render_args(
            input_s,
            out.to_str().unwrap(),
            &[
                "--view",
                "cross-section-xz",
                "--slice-y",
                slice,
                "--slab-thickness",
                "0.5",
                "--size",
                "192",
            ],
        ));
        let (w, h, rgb) = decode_png(&out.join("cross_section_xz.png"));
        let summary = read_json(&out.join("render_summary.json"));
        assert_eq!(summary["view"], "cross-section-xz");
        (w, h, rgb)
    };
    let (w0, h0, at_y0) = render_xz("y0", "0");
    let (_, _, at_y2) = render_xz("y2", "2");
    let (_, _, at_y1) = render_xz("y1", "1");
    assert_eq!((w0, h0), (192, 192));
    let n0 = non_background_pixels(&at_y0);
    let n2 = non_background_pixels(&at_y2);
    let n1 = non_background_pixels(&at_y1);
    assert!(n0 > 0 && n2 > 0, "slice-y 0 and 2 must both hit geometry");
    assert!(
        n0 > n2,
        "layer Y=0 stack (3 bars) must cover more pixels than single Y=2 bar: {n0} vs {n2}"
    );
    assert_eq!(n1, 0, "slice-y 1 is outside the 0.5 mm slab around Y=0/Y=2");
    assert!(
        distinct_colors(&at_y0) > 6,
        "cross-sections must be shaded, not flat"
    );

    // Mid resolves to the bounds midpoint (Y=1) where nothing lies in the slab.
    let out_mid = tmp.path().join("mid");
    run_ok(&render_args(
        input_s,
        out_mid.to_str().unwrap(),
        &[
            "--view",
            "cross-section-xz",
            "--slice-y",
            "mid",
            "--size",
            "128",
        ],
    ));
    let (_, _, mid_rgb) = decode_png(&out_mid.join("cross_section_xz.png"));
    assert_eq!(non_background_pixels(&mid_rgb), 0, "mid Y=1 slice is empty");

    // YZ slice at X=1 crosses every X0..2 wall; X=5 misses everything.
    let out_yz = tmp.path().join("yz");
    run_ok(&render_args(
        input_s,
        out_yz.to_str().unwrap(),
        &[
            "--view",
            "cross-section-yz",
            "--slice-x",
            "1",
            "--size",
            "192",
        ],
    ));
    let (_, _, yz_rgb) = decode_png(&out_yz.join("cross_section_yz.png"));
    assert!(
        non_background_pixels(&yz_rgb) > 0,
        "YZ slice at X=1 hits walls"
    );
    let out_yz_miss = tmp.path().join("yz_miss");
    run_ok(&render_args(
        input_s,
        out_yz_miss.to_str().unwrap(),
        &[
            "--view",
            "cross-section-yz",
            "--slice-x",
            "5",
            "--size",
            "128",
        ],
    ));
    let (_, _, yz_miss_rgb) = decode_png(&out_yz_miss.join("cross_section_yz.png"));
    assert_eq!(
        non_background_pixels(&yz_miss_rgb),
        0,
        "X=5 misses X0..2 walls"
    );

    // Determinism.
    let out_again = tmp.path().join("y0_again");
    run_ok(&render_args(
        input_s,
        out_again.to_str().unwrap(),
        &[
            "--view",
            "cross-section-xz",
            "--slice-y",
            "0",
            "--size",
            "192",
        ],
    ));
    assert_eq!(
        fs::read(tmp.path().join("y0/cross_section_xz.png")).unwrap(),
        fs::read(out_again.join("cross_section_xz.png")).unwrap()
    );

    // Wrong slice flag for the plane fails closed.
    let bad = run_visual_debug(&[
        "render",
        "--input",
        input_s,
        "--out",
        tmp.path().join("bad").to_str().unwrap(),
        "--view",
        "cross-section-xz",
        "--slice-x",
        "1",
    ]);
    assert!(
        !bad.status.success(),
        "--slice-x on xz view must be rejected"
    );
}

// ───────────────────────────── isometric_3d ───────────────────────────────

#[test]
fn isometric_cutaway_z_scale_cameras_and_determinism() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture(tmp.path(), "iso.gcode", ISOMETRIC_GCODE);
    let input_s = input.to_str().unwrap();

    let render_iso = |name: &str, extra: &[&str]| -> Vec<u8> {
        let out = tmp.path().join(name);
        let mut args = vec![
            "render",
            "--input",
            input_s,
            "--out",
            out.to_str().unwrap(),
            "--view",
            "isometric_3d",
            "--size",
            "192",
        ];
        args.extend_from_slice(extra);
        run_ok(&args);
        fs::read(out.join("isometric_3d.png")).expect("iso png")
    };

    let all = render_iso("all", &[]);
    let all_again = render_iso("all_again", &[]);
    assert_eq!(all, all_again, "isometric render must be deterministic");
    let cut0 = render_iso("cut0", &["--max-layer", "0"]);
    let cut1 = render_iso("cut1", &["--max-layer", "1"]);
    assert_ne!(all, cut0);
    assert_ne!(all, cut1);
    assert_ne!(cut1, cut0);

    let (w, h, all_rgb) = decode_png(&tmp.path().join("all/isometric_3d.png"));
    let (_, _, cut0_rgb) = decode_png(&tmp.path().join("cut0/isometric_3d.png"));
    let (_, _, cut1_rgb) = decode_png(&tmp.path().join("cut1/isometric_3d.png"));
    assert_eq!((w, h), (192, 192));
    let bbox_all = non_bg_bbox(&all_rgb, w, h);
    let bbox_cut1 = non_bg_bbox(&cut1_rgb, w, h);
    let bbox_cut0 = non_bg_bbox(&cut0_rgb, w, h);
    assert!(
        bbox_all.count > bbox_cut0.count,
        "whole 3-layer model must cover more pixels than layer 0 only: {} vs {}",
        bbox_all.count,
        bbox_cut0.count
    );
    assert!(
        bbox_all.count > bbox_cut1.count && bbox_cut1.count > bbox_cut0.count,
        "each added layer must contribute visible geometry ({} > {} > {})",
        bbox_all.count,
        bbox_cut1.count,
        bbox_cut0.count
    );

    // z-scale exaggerates vertical spacing: bounding box height grows.
    let z1 = render_iso("z1", &[]);
    let z3 = render_iso("z3", &["--z-scale", "3.0"]);
    assert_ne!(z1, z3);
    let (_, _, z1_rgb) = decode_png(&tmp.path().join("z1/isometric_3d.png"));
    let (_, _, z3_rgb) = decode_png(&tmp.path().join("z3/isometric_3d.png"));
    let b1 = non_bg_bbox(&z1_rgb, w, h);
    let b3 = non_bg_bbox(&z3_rgb, w, h);
    assert!(
        b3.max_y - b3.min_y > b1.max_y - b1.min_y,
        "z-scale 3.0 must stretch vertical extent ({}px vs {}px)",
        b3.max_y - b3.min_y,
        b1.max_y - b1.min_y
    );

    // Named camera presets are all distinct.
    let mut cam_bytes = Vec::new();
    for cam in ["iso-ne", "iso-nw", "front", "side"] {
        let key = format!("cam_{cam}");
        let bytes = render_iso(&key, &["--camera", cam]);
        assert!(
            non_background_pixels(&decode_png(&tmp.path().join(&key).join("isometric_3d.png")).2)
                > 0
        );
        cam_bytes.push((cam, bytes));
    }
    for i in 0..cam_bytes.len() {
        for j in (i + 1)..cam_bytes.len() {
            assert_ne!(
                cam_bytes[i].1, cam_bytes[j].1,
                "camera presets {} and {} must differ",
                cam_bytes[i].0, cam_bytes[j].0
            );
        }
    }
}

// ─────────────────────────────── compare ──────────────────────────────────

#[test]
fn compare_identical_files_reports_perfect_iou_zero_shift_and_clean_summary() {
    let tmp = TempDir::new().expect("tempdir");
    let gcode = write_fixture(tmp.path(), "square.gcode", COMPARE_SQUARE_GCODE);
    let gcode_s = gcode.to_str().unwrap();
    let out = tmp.path().join("cmp");
    run_ok(&[
        "compare",
        "--pnp",
        gcode_s,
        "--ref",
        gcode_s,
        "--out",
        out.to_str().unwrap(),
        "--layers",
        "0,1",
        "--panel-size",
        "128",
    ]);
    let summary = read_json(&out.join("compare_summary.json"));
    assert_eq!(summary["alignment"]["mode"], "nearest_z");
    assert_eq!(summary["alignment"]["raw_xy_shift_mm"]["dx"], 0.0);
    assert_eq!(summary["alignment"]["raw_xy_shift_mm"]["dy"], 0.0);
    assert_eq!(summary["layers"].as_array().unwrap().len(), 2);
    for row in summary["layers"].as_array().unwrap() {
        assert_eq!(row["coverage_iou_pct"], 100.0);
        assert_eq!(row["pnp_only_pct"], 0.0);
        assert_eq!(row["orca_only_pct"], 0.0);
        assert_eq!(row["delta_z_mm"], 0.0);
        assert_eq!(row["pnp_layer_index"], row["ref_layer_index"]);
    }
    assert_eq!(summary["warning_flags"].as_array().unwrap().len(), 0);
    assert_eq!(summary["warnings"].as_array().unwrap().len(), 0);

    // 3-panel composite dimensions: 3 * 128 + 2 * 2 gap; header strip above.
    let png = out.join("layer_0_compare.png");
    assert!(!out.join("layer_0_shaded_beads_compare.png").exists());
    let (w, h, rgb) = decode_png(&png);
    assert_eq!(w, 3 * 128 + 4);
    assert!(h > 128, "header strip must add height, got {h}");
    assert!(non_background_pixels(&rgb) > 100);
    // Third panel (x >= 2*(128+2)=260) must contain green matched pixels.
    let mut green = 0usize;
    for y in 0..h {
        for x in 260..w {
            if pixel(&rgb, w, x, y) == [54, 200, 96] {
                green += 1;
            }
        }
    }
    assert!(
        green > 0,
        "coverage diff panel must show green matched pixels"
    );

    let md = fs::read_to_string(out.join("compare_summary.md")).expect("markdown summary");
    assert!(md.contains("No warning flags."));
    assert!(md.contains("Per-role parity"));
    assert!(md.contains("Outer wall"));
    assert_eq!(summary["roles"].as_array().unwrap().len(), 1);
    assert_eq!(summary["roles"][0]["role"], "Outer wall");
    assert_eq!(summary["roles"][0]["pnp_move_count"], 4);
    assert_eq!(summary["roles"][0]["ref_move_count"], 4);
    assert_eq!(summary["roles"][0]["warning"], false);
}

#[test]
fn compare_aligns_by_xy_centroid_and_reports_raw_shift() {
    let tmp = TempDir::new().expect("tempdir");
    let pnp = write_fixture(tmp.path(), "pnp.gcode", COMPARE_SQUARE_GCODE);
    let reference = write_fixture(tmp.path(), "ref.gcode", COMPARE_SQUARE_SHIFTED_GCODE);
    let out = tmp.path().join("cmp");
    run_ok(&[
        "compare",
        "--pnp",
        pnp.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--layers",
        "0",
        "--panel-size",
        "128",
    ]);
    let summary = read_json(&out.join("compare_summary.json"));
    // PnP centroid (5,5) - ref centroid (15,9) = (-10,-4); applied to PnP (+10,+4).
    let raw_dx = summary["alignment"]["raw_xy_shift_mm"]["dx"]
        .as_f64()
        .unwrap();
    let raw_dy = summary["alignment"]["raw_xy_shift_mm"]["dy"]
        .as_f64()
        .unwrap();
    assert!(
        (raw_dx + 10.0).abs() < 1e-6,
        "raw dx should be -10, got {raw_dx}"
    );
    assert!(
        (raw_dy + 4.0).abs() < 1e-6,
        "raw dy should be -4, got {raw_dy}"
    );
    let app_dx = summary["alignment"]["applied_to_pnp_mm"]["dx"]
        .as_f64()
        .unwrap();
    let app_dy = summary["alignment"]["applied_to_pnp_mm"]["dy"]
        .as_f64()
        .unwrap();
    assert!((app_dx - 10.0).abs() < 1e-6);
    assert!((app_dy - 4.0).abs() < 1e-6);
    let row = &summary["layers"][0];
    assert_eq!(
        row["coverage_iou_pct"], 100.0,
        "centroid alignment must make translated geometry overlap perfectly"
    );
    assert_eq!(row["pnp_only_pct"], 0.0);
    assert_eq!(row["orca_only_pct"], 0.0);

    // Sanity counterfactual: rendered before alignment, two 10 mm L-shapes
    // offset by 10 mm in X and 4 mm in Y could not reach 100% IoU.
    assert!((raw_dx.abs() > 1.0) && (app_dx.abs() > 1.0));
}

#[test]
fn compare_nearest_z_versus_align_by_index_and_delta_z() {
    let tmp = TempDir::new().expect("tempdir");
    let pnp = write_fixture(tmp.path(), "pnp.gcode", COMPARE_Z_PNP_GCODE);
    let reference = write_fixture(tmp.path(), "ref.gcode", COMPARE_Z_REF_GCODE);
    let pnp_s = pnp.to_str().unwrap();
    let ref_s = reference.to_str().unwrap();

    let out_nearest = tmp.path().join("nearest");
    run_ok(&[
        "compare",
        "--pnp",
        pnp_s,
        "--ref",
        ref_s,
        "--out",
        out_nearest.to_str().unwrap(),
        "--layers",
        "1",
        "--panel-size",
        "128",
    ]);
    let nearest = read_json(&out_nearest.join("compare_summary.json"));
    assert_eq!(nearest["alignment"]["mode"], "nearest_z");
    let row = &nearest["layers"][0];
    assert_eq!(row["pnp_layer_index"], 1);
    assert_eq!(
        row["ref_layer_index"], 0,
        "Z 0.5 matches ref Z 0.5 at index 0"
    );
    assert_eq!(row["delta_z_mm"], 0.0);

    let out_index = tmp.path().join("by_index");
    run_ok(&[
        "compare",
        "--pnp",
        pnp_s,
        "--ref",
        ref_s,
        "--out",
        out_index.to_str().unwrap(),
        "--layers",
        "1",
        "--align-by-index",
        "--panel-size",
        "128",
    ]);
    let by_index = read_json(&out_index.join("compare_summary.json"));
    assert_eq!(by_index["alignment"]["mode"], "by_index");
    let row_idx = &by_index["layers"][0];
    assert_eq!(row_idx["pnp_layer_index"], 1);
    assert_eq!(
        row_idx["ref_layer_index"], 1,
        "by-index pairs PnP 1 with ref 1"
    );
    let dz = row_idx["delta_z_mm"].as_f64().unwrap();
    assert!(
        (dz + 0.3).abs() < 1e-6,
        "Delta Z = 0.5 - 0.8 = -0.3, got {dz}"
    );
}

#[test]
fn compare_flags_role_move_and_volume_divergence_over_two_x() {
    let tmp = TempDir::new().expect("tempdir");
    let pnp = write_fixture(tmp.path(), "pnp.gcode", COMPARE_DIVERGENT_PNP_GCODE);
    let reference = write_fixture(tmp.path(), "ref.gcode", COMPARE_DIVERGENT_REF_GCODE);
    let out = tmp.path().join("cmp");
    run_ok(&[
        "compare",
        "--pnp",
        pnp.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--layers",
        "0",
        "--panel-size",
        "128",
    ]);
    let summary = read_json(&out.join("compare_summary.json"));
    let roles = summary["roles"].as_array().unwrap();
    let outer = roles
        .iter()
        .find(|r| r["role"] == "Outer wall")
        .expect("Outer wall row");
    assert_eq!(outer["pnp_move_count"], 1);
    assert_eq!(outer["ref_move_count"], 5);
    assert_eq!(outer["move_count_warning"], true);
    assert_eq!(outer["volume_warning"], true);
    assert_eq!(outer["warning"], true);
    let ratio = outer["move_count_ratio"].as_f64().unwrap();
    assert!((ratio - 0.2).abs() < 1e-6, "1/5 = 0.2, got {ratio}");
    let div = outer["move_count_divergence"].as_f64().unwrap();
    assert!(
        (div - 5.0).abs() < 1e-6,
        "symmetric divergence 5x, got {div}"
    );

    let flags = summary["warning_flags"].as_array().unwrap();
    assert!(
        flags
            .iter()
            .any(|f| f["role"] == "Outer wall" && f["metric"] == "move_count"),
        "expected a move_count warning flag for Outer wall: {flags:?}"
    );
    assert!(
        flags
            .iter()
            .any(|f| f["role"] == "Outer wall" && f["metric"] == "volume_mm3"),
        "expected a volume_mm3 warning flag for Outer wall: {flags:?}"
    );
    let warnings = summary["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("Outer wall")
                && w.as_str().unwrap_or("").contains("diverges >2.0x")),
        "warnings must name the >2x divergence: {warnings:?}"
    );
    let md = fs::read_to_string(out.join("compare_summary.md")).unwrap();
    assert!(md.contains("diverges >2.0x"));
    assert!(md.contains("⚠"));
}

#[test]
fn compare_flags_uncovered_gap_and_paints_orca_only_blue() {
    let tmp = TempDir::new().expect("tempdir");
    let pnp = write_fixture(tmp.path(), "pnp.gcode", COMPARE_GAP_PNP_GCODE);
    let reference = write_fixture(tmp.path(), "ref.gcode", COMPARE_GAP_REF_GCODE);
    let out = tmp.path().join("cmp");
    run_ok(&[
        "compare",
        "--pnp",
        pnp.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--layers",
        "0",
        "--panel-size",
        "160",
    ]);
    let summary = read_json(&out.join("compare_summary.json"));
    let row = &summary["layers"][0];
    let orca_only = row["orca_only_pct"].as_f64().unwrap();
    assert!(
        orca_only > 5.0,
        "PnP covers only 2 mm of a 10 mm ref wall → uncovered gap > 5%, got {orca_only}"
    );
    assert_eq!(row["pnp_only_pct"], 0.0);
    assert!(row["coverage_iou_pct"].as_f64().unwrap() < 100.0);
    let flags = summary["warning_flags"].as_array().unwrap();
    assert!(
        flags
            .iter()
            .any(|f| f["metric"] == "uncovered_gap_pct" && f["pnp_layer_index"] == 0),
        "expected uncovered_gap_pct flag: {flags:?}"
    );
    let md = fs::read_to_string(out.join("compare_summary.md")).unwrap();
    assert!(md.contains("uncovered gap"));

    // Diff panel: blue (Orca-only) and green (matched) must be present.
    let (w, h, rgb) = decode_png(&out.join("layer_0_compare.png"));
    let panel_x0 = 2 * (160 + 2);
    let mut blue = 0usize;
    let mut green = 0usize;
    let mut red = 0usize;
    for y in 0..h {
        for x in panel_x0..w {
            let px = pixel(&rgb, w, x, y);
            if px == [64, 132, 244] {
                blue += 1;
            } else if px == [54, 200, 96] {
                green += 1;
            } else if px == [232, 64, 56] {
                red += 1;
            }
        }
    }
    assert!(blue > 0, "Orca-only coverage must paint blue");
    assert!(green > 0, "matched coverage must paint green");
    assert_eq!(red, 0, "PnP is a subset of ref, so no PnP-only red pixels");
}

#[test]
fn compare_multi_view_emits_one_composite_per_view() {
    let tmp = TempDir::new().expect("tempdir");
    let gcode = write_fixture(tmp.path(), "square.gcode", COMPARE_SQUARE_GCODE);
    let gcode_s = gcode.to_str().unwrap();
    let out = tmp.path().join("cmp");
    run_ok(&[
        "compare",
        "--pnp",
        gcode_s,
        "--ref",
        gcode_s,
        "--out",
        out.to_str().unwrap(),
        "--layers",
        "0",
        "--views",
        "shaded_beads,isometric_3d,cross_section",
        "--panel-size",
        "128",
    ]);
    let summary = read_json(&out.join("compare_summary.json"));
    let layers = summary["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 3, "one composite per selected view");
    let views: Vec<&str> = layers
        .iter()
        .map(|r| r["view"].as_str().expect("view field"))
        .collect();
    assert_eq!(views, vec!["shaded_beads", "isometric_3d", "cross_section"]);
    for token in ["shaded_beads", "isometric_3d", "cross_section"] {
        let name = format!("layer_0_{token}_compare.png");
        let path = out.join(&name);
        assert!(path.exists(), "missing {name}");
        let (w, h, rgb) = decode_png(&path);
        assert_eq!(w, 3 * 128 + 4);
        assert!(h > 128);
        assert!(non_background_pixels(&rgb) > 50, "{name} must not be blank");
    }
    assert_eq!(summary["views"].as_array().unwrap().len(), 3);
    // Every view on identical inputs reports full coverage.
    for row in layers {
        assert_eq!(row["coverage_iou_pct"], 100.0, "view {:?}", row["view"]);
    }
}

#[test]
fn compare_align_by_index_warns_when_ref_layer_index_missing() {
    let tmp = TempDir::new().expect("tempdir");
    let a = write_fixture(tmp.path(), "a.gcode", COMPARE_SQUARE_GCODE);
    let b = write_fixture(tmp.path(), "b.gcode", WIDE_BEAD_GCODE);
    let out = tmp.path().join("cmp");
    // --layers 0 exists in both; index 1 only exists in `a`.
    let res = run_visual_debug(&[
        "compare",
        "--pnp",
        a.to_str().unwrap(),
        "--ref",
        b.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--align-by-index",
        "--layers",
        "0,1",
        "--panel-size",
        "128",
    ]);
    assert!(res.status.success());
    let summary = read_json(&out.join("compare_summary.json"));
    assert_eq!(summary["layers"].as_array().unwrap().len(), 1);
    let warnings = summary["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("no OrcaSlicer layer")),
        "missing index-1 ref layer must be warned: {warnings:?}"
    );
}
