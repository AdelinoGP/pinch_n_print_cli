//! Packet `orca-feature-gaps_16` Step 4: ADR-0076 `claim:support-interface-fill`
//! holder dispatch, geometry parity, and startup validation.

#![allow(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use slicer_ir::MeshIR;
use slicer_runtime::run::{run_slice, SliceRunOptions};
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    repo_root().join("modules").join("core-modules")
}

fn core_module_dirs_excluding(exclude: &str) -> Vec<PathBuf> {
    let root = core_modules_dir();
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .expect("read core-modules dir")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_dir() && path.file_name().and_then(|name| name.to_str()) != Some(exclude)
        })
        .collect();
    dirs.sort();
    dirs
}

fn write_config(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    fs::write(
        &path,
        serde_json::to_string_pretty(value).expect("serialize config"),
    )
    .expect("write config");
    path
}

fn write_box_triangles(
    out: &mut Vec<u8>,
    count: &mut u32,
    min: (f32, f32, f32),
    max: (f32, f32, f32),
) {
    let (x0, y0, z0) = min;
    let (x1, y1, z1) = max;
    let vertices = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let indices = [
        0usize, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
        6, 3, 0, 4, 3, 4, 7,
    ];
    for tri in indices.chunks_exact(3) {
        let a = vertices[tri[0]];
        let b = vertices[tri[1]];
        let c = vertices[tri[2]];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let normal = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        let normal = if length > 0.0 {
            [normal[0] / length, normal[1] / length, normal[2] / length]
        } else {
            [0.0, 0.0, 1.0]
        };
        for value in normal {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for vertex in [a, b, c] {
            for value in vertex {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        *count += 1;
    }
}

/// Binary STL of a 20 x 20 mm roof floating at z = 4..10 on a 6 x 6 mm base at
/// z = 0..1. The 3 mm gap between base top and roof bottom produces free-air
/// support carrier layers and a 3-layer interface band covering even and odd
/// layer indices.
fn overhang_mesh() -> Arc<MeshIR> {
    let mut body = vec![0u8; 80];
    let mut count = 0u32;
    write_box_triangles(&mut body, &mut count, (7.0, 7.0, 0.0), (13.0, 13.0, 1.0));
    write_box_triangles(&mut body, &mut count, (0.0, 0.0, 4.0), (20.0, 20.0, 10.0));
    let mut bytes = Vec::with_capacity(84 + count as usize * 50);
    bytes.extend_from_slice(&body[..80]);
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&body[80..]);
    let dir = TempDir::new().expect("temp dir");
    let stl = dir.path().join("overhang.stl");
    fs::write(&stl, bytes).expect("write overhang STL");
    let mesh = slicer_model_io::load_model(&stl).expect("load overhang STL");
    let _ = dir;
    Arc::new(mesh)
}

fn run_slice_quiet(
    mesh: Arc<MeshIR>,
    config_path: &Path,
    output_path: Option<&Path>,
    module_dirs: Vec<PathBuf>,
    no_integrated_modules: bool,
) -> Result<slicer_runtime::SliceOutcome, slicer_runtime::SliceRunError> {
    run_slice(SliceRunOptions {
        mesh,
        model_label: "support-interface-fill-holder-dispatch".to_string(),
        config_path: Some(config_path.to_path_buf()),
        output_path: output_path.map(Path::to_path_buf),
        module_dirs,
        no_default_module_paths: true,
        no_integrated_modules,
        progress_events: false,
        ..SliceRunOptions::default()
    })
}

fn parse_axis(token: &str, prefix: char) -> Option<f64> {
    token
        .strip_prefix(prefix)
        .or_else(|| token.strip_prefix(prefix.to_ascii_lowercase()))
        .and_then(|value| value.parse::<f64>().ok())
}

fn parse_xy(line: &str) -> Option<(f64, f64)> {
    let mut x = None;
    let mut y = None;
    for token in line.split_whitespace() {
        if let Some(value) = parse_axis(token, 'X') {
            x = Some(value);
        } else if let Some(value) = parse_axis(token, 'Y') {
            y = Some(value);
        }
    }
    match (x, y) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    }
}

fn parse_e(line: &str) -> Option<f64> {
    line.split_whitespace()
        .find_map(|token| parse_axis(token, 'E'))
}

fn angle_mod_180(dx: f64, dy: f64) -> f64 {
    let degrees = dy.atan2(dx).to_degrees();
    ((degrees % 180.0) + 180.0) % 180.0
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let delta = (a - b).abs();
    delta.min(180.0 - delta)
}

#[derive(Default)]
struct InterfaceLayerStats {
    /// Extruded `;TYPE:Support interface` segments.
    segments: usize,
    /// Segment directions mod 180°.
    directions: Vec<f64>,
}

fn parse_interface_gcode(gcode: &str) -> BTreeMap<u32, InterfaceLayerStats> {
    let mut layer_index = 0u32;
    let mut in_interface = false;
    let mut current_position: Option<(f64, f64)> = None;
    let mut stats: BTreeMap<u32, InterfaceLayerStats> = BTreeMap::new();
    for raw in gcode.lines() {
        let line = raw.trim();
        if line == ";LAYER_CHANGE" {
            layer_index += 1;
            continue;
        }
        if line.starts_with(";TYPE:") {
            in_interface = line == ";TYPE:Support interface";
            continue;
        }
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let is_g0 = line.starts_with("G0 ") || line.starts_with("G0\t");
        let is_g1 = line.starts_with("G1 ") || line.starts_with("G1\t");
        if !is_g0 && !is_g1 {
            continue;
        }
        let Some(position) = parse_xy(line) else {
            continue;
        };
        let extrusion = is_g1 && parse_e(line).is_some_and(|e| e > 0.0);
        if extrusion && in_interface {
            if let Some(previous) = current_position {
                let dx = position.0 - previous.0;
                let dy = position.1 - previous.1;
                let length = dx.hypot(dy);
                if length >= 0.3 {
                    let entry = stats.entry(layer_index).or_default();
                    entry.segments += 1;
                    entry.directions.push(angle_mod_180(dx, dy));
                }
            }
        }
        current_position = Some(position);
    }
    stats
}

fn direction_present(stats: &InterfaceLayerStats, target: f64) -> bool {
    stats
        .directions
        .iter()
        .any(|direction| angle_delta(*direction, target) < 0.6)
}

fn write_slice_config(dir: &Path, holder: Option<&str>) -> PathBuf {
    let mut config = json!({
        "enable_support": true,
        "support_type": "normal(auto)",
        "support_interface_top_layers": 3,
        "support_angle": 0.0,
        "support_base_pattern_spacing": 2.5,
        "line_width": 0.4,
        "layer_height": 0.2,
        "nozzle_diameter": 0.4,
    });
    if let Some(holder) = holder {
        config["support_interface_fill_holder"] = Value::String(holder.to_string());
    }
    write_config(
        dir,
        &format!("slice-{}.json", holder.unwrap_or("default")),
        &config,
    )
}

#[test]
fn support_interface_fill_holder_dispatch() {
    let dir = TempDir::new().expect("temp dir");
    let mesh = overhang_mesh();

    // Default holder: one family at support_angle + 90° on every interface
    // layer (canonical `SupportParameters::support_interface_angle`'s constant
    // arm), asserted per layer index.
    let default_config = write_slice_config(dir.path(), None);
    let default_outcome = run_slice_quiet(
        Arc::clone(&mesh),
        &default_config,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect("default slice must succeed");
    let default_stats = parse_interface_gcode(&default_outcome.gcode_text);
    let default_layers: Vec<u32> = default_stats
        .iter()
        .filter(|(_, stats)| stats.segments > 0)
        .map(|(layer, _)| *layer)
        .collect();
    assert!(
        default_layers.len() >= 2,
        "fixture must have at least two interface layers, got {default_layers:?}"
    );
    let even = default_layers.iter().find(|layer| *layer % 2 == 0);
    let odd = default_layers.iter().find(|layer| *layer % 2 == 1);
    assert!(
        even.is_some() && odd.is_some(),
        "fixture must cover both even and odd interface layer indices, got {default_layers:?}"
    );
    for layer in &default_layers {
        let stats = &default_stats[layer];
        assert!(
            direction_present(stats, 90.0),
            "layer {layer}: default holder must draw the interface at support_angle+90° (90°); got {:?}",
            stats.directions
        );
        for direction in &stats.directions {
            assert!(
                angle_delta(*direction, 90.0) < 0.6,
                "layer {layer}: default holder must emit one family at 90°, got {direction}"
            );
        }
    }

    // Grid holder: two families at support_angle and support_angle + 90° on
    // every interface layer, strictly more segments than the default holder.
    let grid_config = write_slice_config(dir.path(), Some("traditional-support-interface-grid"));
    let grid_outcome = run_slice_quiet(
        Arc::clone(&mesh),
        &grid_config,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect("grid-holder slice must succeed");
    let grid_stats = parse_interface_gcode(&grid_outcome.gcode_text);
    let grid_layers: Vec<u32> = grid_stats
        .iter()
        .filter(|(_, stats)| stats.segments > 0)
        .map(|(layer, _)| *layer)
        .collect();
    assert!(
        grid_layers.len() >= default_layers.len(),
        "grid holder must cover every default interface layer: grid={grid_layers:?} default={default_layers:?}"
    );
    for layer in &default_layers {
        let stats = grid_stats
            .get(layer)
            .unwrap_or_else(|| panic!("layer {layer}: grid holder emitted no interface segments"));
        assert!(
            direction_present(stats, 0.0),
            "layer {layer}: grid holder must emit the support_angle family (0°), got {:?}",
            stats.directions
        );
        assert!(
            direction_present(stats, 90.0),
            "layer {layer}: grid holder must emit the support_angle+90° family (90°), got {:?}",
            stats.directions
        );
        for direction in &stats.directions {
            assert!(
                angle_delta(*direction, 0.0) < 0.6 || angle_delta(*direction, 90.0) < 0.6,
                "layer {layer}: grid holder emitted unexpected direction {direction}"
            );
        }
        assert!(
            stats.segments > default_stats[layer].segments,
            "layer {layer}: grid holder must emit strictly more interface segments than default \
             (grid={}, default={})",
            stats.segments,
            default_stats[layer].segments
        );
    }
}

#[test]
fn invalid_holder_validation() {
    let dir = TempDir::new().expect("temp dir");
    let mesh = overhang_mesh();

    let missing = write_config(
        dir.path(),
        "missing-holder.json",
        &json!({
            "enable_support": true,
            "support_interface_fill_holder": "traditional-support-interface-typo"
        }),
    );
    let error = run_slice_quiet(
        Arc::clone(&mesh),
        &missing,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect_err("an unloaded interface holder must fail startup validation");
    let message = error.to_string();
    assert!(
        message.contains("UnmatchedClaimHolder"),
        "expected UnmatchedClaimHolder, got: {message}"
    );
    assert!(
        message.contains("claim:support-interface-fill"),
        "expected claim:support-interface-fill in diagnostic, got: {message}"
    );

    let non_holder = write_config(
        dir.path(),
        "non-holder.json",
        &json!({
            "enable_support": true,
            "support_interface_fill_holder": "traditional-support-body"
        }),
    );
    let error = run_slice_quiet(
        Arc::clone(&mesh),
        &non_holder,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect_err("a loaded module without claim:support-interface-fill must fail validation");
    let message = error.to_string();
    assert!(
        message.contains("ClaimHolderDoesNotDeclareClaim"),
        "expected ClaimHolderDoesNotDeclareClaim, got: {message}"
    );
    assert!(
        message.contains("claim:support-interface-fill"),
        "expected claim:support-interface-fill in diagnostic, got: {message}"
    );

    let disabled = write_config(
        dir.path(),
        "disabled.json",
        &json!({
            "enable_support": false,
            "support_interface_fill_holder": "traditional-support-interface-typo"
        }),
    );
    run_slice_quiet(
        Arc::clone(&mesh),
        &disabled,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect("disabled support must skip interface-fill holder validation");

    let tree = write_config(
        dir.path(),
        "tree.json",
        &json!({
            "enable_support": true,
            "support_family": "tree",
            "support_interface_fill_holder": "traditional-support-interface-typo"
        }),
    );
    run_slice_quiet(
        Arc::clone(&mesh),
        &tree,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect("tree family must skip traditional interface-fill holder validation");

    let removed = write_config(
        dir.path(),
        "removed.json",
        &json!({
            "enable_support": true,
            "support_interface_fill_holder": "traditional-support-interface-grid"
        }),
    );
    let module_dirs = core_module_dirs_excluding("traditional-support-interface-grid");
    let error = run_slice_quiet(mesh, &removed, None, module_dirs, true)
        .expect_err("removing the configured interface holder module must fail validation");
    let message = error.to_string();
    assert!(
        message.contains("UnmatchedClaimHolder"),
        "expected UnmatchedClaimHolder when the holder module is absent, got: {message}"
    );
    assert!(
        message.contains("claim:support-interface-fill"),
        "expected claim:support-interface-fill in diagnostic, got: {message}"
    );

    // Default resolved holder is the traditional-support renderer when the key
    // is absent: both names match a loaded declaring holder.
    let holders = slicer_ir::resolved_config::HOST_RUNTIME_KEYS
        .iter()
        .map(|row| row.key)
        .collect::<BTreeSet<_>>();
    assert!(holders.contains("support_interface_fill_holder"));
    assert_eq!(
        slicer_ir::ResolvedConfig::default().support_interface_fill_holder(),
        "traditional-support"
    );
}
