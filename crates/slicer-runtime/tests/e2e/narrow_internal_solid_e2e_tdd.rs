//! Packet 64 AC-9 — end-to-end narrow internal-solid discrimination.
//!
//! Slices a 20 × 20 × 3 mm block with a 10 mm rib whose **fill-area** width is
//! 0.6 mm (the rib mesh is widened by the port's wall inset, and the committed
//! `InfillIR` narrow bucket is measured before the G-code is trusted).
//!
//! With `detect_narrow_internal_solid_infill` on (the canonical default), the
//! rib is filled by `FillConcentricInternal`, so the internal-solid extrusion
//! there runs along the rib axis. With it off, the rectilinear default holder
//! scans the rib at `infill_direction` (45°).

use pnp_cli_locator::pnp_cli_bin;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Mesh rib height: the 0.6 mm fill area plus the port's measured wall inset
/// (0.56 mm per side) on each edge.
const RIB_MESH_MM: f32 = 1.72;
/// The target fill-area width the split must see (canonical `2·s = 0.814`).
const RIB_FILL_MM: f32 = 0.6;
/// Rib starts at `x = 20`, so the "well inside the rib" window starts here.
const RIB_WINDOW_START_MM: f64 = 21.0;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root canonicalize")
}

fn scratch_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("narrow_internal_solid_e2e");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// ASCII STL of the T profile `[0,20]² ∪ ([20,30] × [9.25, 9.25+rib])`
/// extruded 3 mm: two cap rectangles (square + rib) and one side wall per
/// profile edge, so every edge is shared by exactly two triangles.
fn write_t_stl(path: &Path, rib_mesh: f32) {
    let rib_min = 10.0 - rib_mesh / 2.0;
    let rib_max = 10.0 + rib_mesh / 2.0;
    let profile: [(f32, f32); 8] = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, rib_min),
        (30.0, rib_min),
        (30.0, rib_max),
        (20.0, rib_max),
        (20.0, 20.0),
        (0.0, 20.0),
    ];
    let top = 3.0_f32;

    let mut facets: Vec<[(f32, f32, f32); 3]> = Vec::new();
    // Caps: the square and the rib, each as two triangles (counter-clockwise
    // seen from +Z for the top, reversed for the bottom).
    let caps: [[(f32, f32); 4]; 2] = [
        [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)],
        [
            (20.0, rib_min),
            (30.0, rib_min),
            (30.0, rib_max),
            (20.0, rib_max),
        ],
    ];
    for cap in caps {
        for triangle in [[0usize, 1, 2], [0, 2, 3]] {
            let a = cap[triangle[0]];
            let b = cap[triangle[1]];
            let c = cap[triangle[2]];
            facets.push([(a.0, a.1, top), (b.0, b.1, top), (c.0, c.1, top)]);
            facets.push([(a.0, a.1, 0.0), (c.0, c.1, 0.0), (b.0, b.1, 0.0)]);
        }
    }
    // Side walls: one quad (two triangles) per profile edge.
    for index in 0..profile.len() {
        let a = profile[index];
        let b = profile[(index + 1) % profile.len()];
        let (a0, a1) = ((a.0, a.1, 0.0), (a.0, a.1, top));
        let (b0, b1) = ((b.0, b.1, 0.0), (b.0, b.1, top));
        facets.push([a0, b0, b1]);
        facets.push([a0, b1, a1]);
    }

    let mut text = String::from("solid narrow_solid_fixture\n");
    for facet in facets {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for vertex in facet {
            text.push_str(&format!("vertex {} {} {}\n", vertex.0, vertex.1, vertex.2));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid narrow_solid_fixture\n");
    std::fs::write(path, text).expect("write fixture STL");
}

fn write_config(path: &Path, detect_narrow: Option<bool>) {
    let mut body = serde_json::json!({
        "layer_height": 0.2,
        "initial_layer_print_height": 0.2,
        "nozzle_diameter": 0.4,
        "wall_loops": 1,
        "filament_diameter": 1.75,
        "top_shell_layers": 5,
        "bottom_shell_layers": 3,
        "infill_direction": 45.0,
        "internal_solid_infill_line_width": 0.45,
    });
    if let Some(detect) = detect_narrow {
        if let Some(map) = body.as_object_mut() {
            map.insert(
                "detect_narrow_internal_solid_infill".to_string(),
                serde_json::Value::Bool(detect),
            );
        }
    }
    std::fs::write(path, serde_json::to_vec(&body).expect("serialize config"))
        .expect("write config");
}

fn slice(model: &Path, config: &Path, out: &Path) -> String {
    let root = repo_root();
    let proc = Command::new(pnp_cli_bin())
        .args(["slice", "--model"])
        .arg(model)
        .args(["--config"])
        .arg(config)
        .args(["--output"])
        .arg(out)
        .args(["--module-dir"])
        .arg(root.join("modules/core-modules"))
        .output()
        .expect("pnp_cli slice executes");
    assert!(
        proc.status.success(),
        "pnp_cli slice failed: {}",
        String::from_utf8_lossy(&proc.stderr)
    );
    std::fs::read_to_string(out).expect("read g-code")
}

/// Capture the committed `Layer::Infill` IR and return the narrow bucket's
/// covered y-span at `x = 25 mm` (inside the rib), in mm. At the 45° scan the
/// narrow band is diagonal, so a bounding box is not the fill width; the
/// cross-section is.
///
/// The bundle stores typed captures under `images[].typed_capture.value`; the
/// `InfillIR` path points are millimetres while polygon contours stay in the
/// port's 100 nm units.
fn narrow_bucket_rib_width(model: &Path, config: &Path) -> f32 {
    let root = repo_root();
    let scratch = scratch_dir();
    let request = scratch.join("request.json");
    let output = scratch.join("bundle");
    let _ = std::fs::remove_dir_all(&output);
    let body = serde_json::json!({
        "schema_version": "1.0.0",
        "source": {
            "kind": "model",
            "model": model,
            "config": config,
            "module_dirs": [root.join("modules/core-modules")],
            "path": null
        },
        "layers": [{"start": 0, "end": 1000}],
        "taps": ["Layer::Infill"],
        "visualizations": [],
        "resolution_scale": 1,
        "frame": "model"
    });
    std::fs::write(
        &request,
        serde_json::to_vec(&body).expect("serialize request"),
    )
    .expect("write visual-debug request");
    let proc = Command::new(pnp_cli_bin())
        .args(["visual-debug", "--request"])
        .arg(&request)
        .args(["--output"])
        .arg(&output)
        .output()
        .expect("pnp_cli visual-debug executes");
    assert!(
        proc.status.success(),
        "pnp_cli visual-debug failed: {}",
        String::from_utf8_lossy(&proc.stderr)
    );

    let manifest: Value = serde_json::from_slice(
        &std::fs::read(output.join("manifest.json")).expect("read visual-debug manifest"),
    )
    .expect("parse visual-debug manifest");
    let units_per_mm = 10_000.0_f32;
    let mut height = 0.0_f32;
    for image in manifest["images"].as_array().into_iter().flatten() {
        let value = &image["typed_capture"]["value"];
        for region in value["regions"].as_array().into_iter().flatten() {
            for polygon in region["narrow_internal_solid_fill"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let Some(points) = polygon["contour"]["points"].as_array() else {
                    continue;
                };
                let ring: Vec<(f32, f32)> = points
                    .iter()
                    .map(|point| {
                        (
                            point["x"].as_f64().unwrap_or(0.0) as f32 / units_per_mm,
                            point["y"].as_f64().unwrap_or(0.0) as f32 / units_per_mm,
                        )
                    })
                    .collect();
                // Crossings of the ring with the vertical line x = 25.
                let mut crossings = Vec::new();
                for index in 0..ring.len() {
                    let a = ring[index];
                    let b = ring[(index + 1) % ring.len()];
                    if (a.0 - 25.0) * (b.0 - 25.0) <= 0.0 && a.0 != b.0 {
                        let t = (25.0 - a.0) / (b.0 - a.0);
                        crossings.push(a.1 + t * (b.1 - a.1));
                    }
                }
                if crossings.len() >= 2 {
                    let min_y = crossings.iter().cloned().fold(f32::MAX, f32::min);
                    let max_y = crossings.iter().cloned().fold(f32::MIN, f32::max);
                    height = height.max(max_y - min_y);
                }
            }
        }
    }
    height
}

/// Model→G-code translation in mm, derived from the outer wall: the wall is
/// inset by half its own line width from the model boundary, and the fixture's
/// model origin is `(0, 0)`.
fn object_offset(gcode: &str) -> (f64, f64) {
    /// The header's `outer_wall_line_width`.
    const OUTER_WALL_HALF_MM: f64 = 0.2;
    let mut in_type = false;
    let mut pos = (0.0_f64, 0.0_f64);
    let mut min = (f64::MAX, f64::MAX);
    for raw in gcode.lines() {
        let line = raw.trim();
        if let Some(label) = line.strip_prefix(";TYPE:") {
            in_type = label.trim() == "Outer wall";
            continue;
        }
        if !(line.starts_with("G0") || line.starts_with("G1")) {
            continue;
        }
        let mut x = None;
        let mut y = None;
        for token in line.split_whitespace() {
            if token.len() < 2 {
                continue;
            }
            let parsed =
                |prefix: char| -> Option<f64> { token.strip_prefix(prefix)?.parse::<f64>().ok() };
            if let Some(value) = parsed('X') {
                x = Some(value);
            } else if let Some(value) = parsed('Y') {
                y = Some(value);
            }
        }
        let next = (x.unwrap_or(pos.0), y.unwrap_or(pos.1));
        if in_type {
            min.0 = min.0.min(next.0);
            min.1 = min.1.min(next.1);
        }
        pos = next;
    }
    assert!(
        min.0.is_finite() && min.1.is_finite(),
        "the print must contain an outer wall to locate the object"
    );
    (min.0 - OUTER_WALL_HALF_MM, min.1 - OUTER_WALL_HALF_MM)
}

struct Extruding {
    start: (f64, f64),
    end: (f64, f64),
    length: f64,
    angle_deg: f64,
}

/// `;TYPE:Internal solid infill` extruding moves.
fn internal_solid_moves(gcode: &str) -> Vec<Extruding> {
    let mut moves = Vec::new();
    let mut in_type = false;
    let mut z = 0.0_f64;
    let mut pos = (0.0_f64, 0.0_f64);
    let mut last_e = 0.0_f64;
    let mut relative_e = true;
    for raw in gcode.lines() {
        let line = raw.trim();
        if let Some(label) = line.strip_prefix(";TYPE:") {
            in_type = label.trim() == "Internal solid infill";
            continue;
        }
        if let Some(value) = line.strip_prefix(";Z:") {
            z = value.trim().parse().unwrap_or(z);
            continue;
        }
        if line == "M83" {
            relative_e = true;
            continue;
        }
        if line == "M82" {
            relative_e = false;
            continue;
        }
        if !(line.starts_with("G0") || line.starts_with("G1")) {
            continue;
        }
        let mut x = None;
        let mut y = None;
        let mut e = None;
        for token in line.split_whitespace() {
            if token.len() < 2 {
                continue;
            }
            let parsed =
                |prefix: char| -> Option<f64> { token.strip_prefix(prefix)?.parse::<f64>().ok() };
            if let Some(value) = parsed('X') {
                x = Some(value);
            } else if let Some(value) = parsed('Y') {
                y = Some(value);
            } else if let Some(value) = parsed('E') {
                e = Some(value);
            }
        }
        let next = (x.unwrap_or(pos.0), y.unwrap_or(pos.1));
        if !in_type {
            pos = next;
            if let Some(value) = e {
                last_e = value;
            }
            continue;
        }
        if let Some(value) = e {
            let delta = if relative_e { value } else { value - last_e };
            last_e = value;
            if delta > 0.0 {
                let dx = next.0 - pos.0;
                let dy = next.1 - pos.1;
                let length = (dx * dx + dy * dy).sqrt();
                if length > 0.0 {
                    moves.push(Extruding {
                        start: pos,
                        end: next,
                        length,
                        angle_deg: dy.atan2(dx).to_degrees(),
                    });
                }
            }
        }
        pos = next;
    }
    moves
}

fn fraction_within(moves: &[Extruding], target_deg: f64, tolerance_deg: f64) -> f64 {
    let total: f64 = moves.iter().map(|m| m.length).sum();
    if total <= 0.0 {
        return 0.0;
    }
    let matching: f64 = moves
        .iter()
        .filter(|m| {
            let mut delta = (m.angle_deg - target_deg).abs() % 180.0;
            if delta > 90.0 {
                delta = 180.0 - delta;
            }
            delta <= tolerance_deg
        })
        .map(|m| m.length)
        .sum();
    matching / total
}

fn config_block_value(gcode: &str, key: &str) -> Option<String> {
    for raw in gcode.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("; ") {
            if let Some((name, value)) = rest.split_once(" = ") {
                if name.trim() == key {
                    return Some(value.trim().to_string());
                }
            }
        }
    }
    None
}

/// AC-9: the rib is filled along its axis with the key on, scanned at 45° with
/// it off, and the CONFIG_BLOCK carries both keys.
#[test]
fn narrow_internal_solid_e2e() {
    let scratch = scratch_dir();
    let model = scratch.join("narrow_solid_fixture.stl");
    write_t_stl(&model, RIB_MESH_MM);

    // The fill-area width the split receives, measured from the committed IR
    // before the G-code is trusted.
    let default_config = scratch.join("config-default.json");
    write_config(&default_config, None);
    let fill_width = narrow_bucket_rib_width(&model, &default_config);
    assert!(
        (fill_width - RIB_FILL_MM).abs() <= 0.05,
        "the rib's fill-area width must be {RIB_FILL_MM} mm at x = 25, measured {fill_width} mm from the committed narrow bucket"
    );

    let on_gcode = slice(&model, &default_config, &scratch.join("on.gcode"));
    let offset = object_offset(&on_gcode);
    // Model-space rib window: `x >= 21` and `|y - 10| <= 2`.
    let in_rib = |m: &Extruding| {
        let mid_x = 0.5 * (m.start.0 + m.end.0) - offset.0;
        let mid_y = 0.5 * (m.start.1 + m.end.1) - offset.1;
        mid_x >= RIB_WINDOW_START_MM && (mid_y - 10.0).abs() <= 2.0
    };
    let on_moves: Vec<Extruding> = internal_solid_moves(&on_gcode)
        .into_iter()
        .filter(in_rib)
        .collect();
    assert!(
        !on_moves.is_empty(),
        "the rib must carry internal-solid extrusions with the key on"
    );
    let along_rib = fraction_within(&on_moves, 0.0, 5.0);
    let along_45 = fraction_within(&on_moves, 45.0, 5.0);
    assert!(
        along_rib >= 0.90,
        "at least 90% of the rib's internal-solid length must run along the rib axis, measured {along_rib}"
    );
    assert!(
        along_45 <= 0.05,
        "at most 5% may run at the rectilinear 45°, measured {along_45}"
    );

    let off_config = scratch.join("config-off.json");
    write_config(&off_config, Some(false));
    let off_gcode = slice(&model, &off_config, &scratch.join("off.gcode"));
    let off_moves: Vec<Extruding> = internal_solid_moves(&off_gcode)
        .into_iter()
        .filter(in_rib)
        .collect();
    assert!(
        !off_moves.is_empty(),
        "the rib must carry internal-solid extrusions with the key off"
    );
    let off_45 = fraction_within(&off_moves, 45.0, 5.0);
    assert!(
        off_45 >= 0.40,
        "with the key off at least 40% of the rib's length must run at 45°, measured {off_45}"
    );

    assert_eq!(
        config_block_value(&on_gcode, "detect_narrow_internal_solid_infill").as_deref(),
        Some("1"),
        "the CONFIG_BLOCK must carry detect_narrow_internal_solid_infill = 1"
    );
    assert_eq!(
        config_block_value(&off_gcode, "detect_narrow_internal_solid_infill").as_deref(),
        Some("0"),
        "the CONFIG_BLOCK must carry detect_narrow_internal_solid_infill = 0"
    );
    let seam_gap: f64 = config_block_value(&on_gcode, "seam_gap")
        .expect("the CONFIG_BLOCK must carry seam_gap")
        .parse()
        .expect("seam_gap must serialize as a number");
    assert!(
        (seam_gap - 0.04).abs() < 1e-9,
        "the CONFIG_BLOCK must carry the resolved seam_gap 0.04 (10% of a 0.4 mm nozzle), got {seam_gap}"
    );
}
