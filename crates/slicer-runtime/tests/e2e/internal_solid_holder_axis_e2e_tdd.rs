//! AC-9: end-to-end internal-solid holder axis on a 20 x 20 x 4 mm cube.

use pnp_cli_locator::pnp_cli_bin;
use std::path::{Path, PathBuf};
use std::process::Command;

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
        .join("internal_solid_holder_axis_e2e");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// ASCII STL of an axis-aligned 20 x 20 x 4 mm box on the bed at the origin.
fn write_cube_stl(path: &Path) {
    let v = [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [20.0, 20.0, 0.0],
        [0.0, 20.0, 0.0],
        [0.0, 0.0, 4.0],
        [20.0, 0.0, 4.0],
        [20.0, 20.0, 4.0],
        [0.0, 20.0, 4.0],
    ];
    let tris = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    let mut s = String::from("solid cube\n");
    for t in tris {
        s.push_str("facet normal 0 0 0\nouter loop\n");
        for i in t {
            s.push_str(&format!("vertex {} {} {}\n", v[i][0], v[i][1], v[i][2]));
        }
        s.push_str("endloop\nendfacet\n");
    }
    s.push_str("endsolid cube\n");
    std::fs::write(path, s).expect("write cube STL");
}

fn write_config(path: &Path, extra: serde_json::Value) {
    let mut body = serde_json::json!({
        "layer_height": 0.2,
        "initial_layer_print_height": 0.2,
        "nozzle_diameter": 0.4,
        "wall_loops": 2,
        "filament_diameter": 1.75,
        "top_shell_layers": 4,
        "bottom_shell_layers": 4,
    });
    if let (Some(base), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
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

/// All blocks for `TYPE:` markers, in file order, as `(label, block_text)`.
fn type_blocks(gcode: &str) -> Vec<(String, String)> {
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, String)> = None;
    for raw in gcode.lines() {
        if let Some(label) = raw.trim().strip_prefix(";TYPE:") {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
            current = Some((label.trim().to_string(), String::new()));
            continue;
        }
        let trimmed = raw.trim();
        if trimmed.starts_with(";LAYER_CHANGE")
            || trimmed.starts_with(";Z:")
            || trimmed.starts_with(";HEIGHT:")
            || trimmed.starts_with("; path-optimization layer")
            || trimmed.starts_with("; filament used")
            || trimmed.starts_with("PRINT_END")
            || trimmed.starts_with("; CONFIG_BLOCK")
        {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
            continue;
        }
        if let Some((_, text)) = current.as_mut() {
            text.push_str(raw);
            text.push('\n');
        }
    }
    if let Some(block) = current {
        blocks.push(block);
    }
    blocks
}

fn blocks_of<'a>(blocks: &'a [(String, String)], label: &str) -> Vec<&'a str> {
    blocks
        .iter()
        .filter(|(kind, _)| kind == label)
        .map(|(_, text)| text.as_str())
        .collect()
}

/// One decoded extruding move: start/end XY and layer z.
#[derive(Clone, Copy)]
struct Move {
    start: (f64, f64),
    end: (f64, f64),
    z: f64,
}

fn decode_extruding_moves(block: &str) -> Vec<Move> {
    let mut moves = Vec::new();
    let mut pos = (0.0f64, 0.0f64);
    let mut z = 0.0f64;
    let mut relative_e = true;
    let mut last_e = 0.0f64;
    let tok_val = |tok: &str| -> Option<f64> { tok[1..].parse::<f64>().ok() };
    for raw in block.lines() {
        let line = raw.trim();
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
        let mut zz = None;
        for tok in line.split_whitespace() {
            if tok.len() < 2 {
                continue;
            }
            match tok.as_bytes()[0] {
                b'X' => x = tok_val(tok),
                b'Y' => y = tok_val(tok),
                b'E' => e = tok_val(tok),
                b'Z' => zz = tok_val(tok),
                _ => {}
            }
        }
        let new_pos = (x.unwrap_or(pos.0), y.unwrap_or(pos.1));
        if let Some(value) = zz {
            z = value;
        }
        if let Some(e_val) = e {
            let delta = if relative_e { e_val } else { e_val - last_e };
            last_e = e_val;
            if delta > 0.0 && line.starts_with("G1") {
                moves.push(Move {
                    start: pos,
                    end: new_pos,
                    z,
                });
            }
        }
        pos = new_pos;
    }
    moves
}

/// Monotonic precedence: every infill segment is emitted after every
/// y-overlapping segment on the line to its left (normal coordinate smaller).
fn assert_monotonic_precedence(block: &str, layer_z: f64, layer_index: u32) -> usize {
    let moves = decode_extruding_moves(block);
    let theta = (45.0_f64 + if layer_index % 2 == 1 { 90.0 } else { 0.0 }).to_radians();
    let (dx, dy) = (theta.cos(), theta.sin());
    let (nx, ny) = (-theta.sin(), theta.cos());
    let mut segments: Vec<(f64, f64, f64, usize)> = Vec::new(); // normal, t_min, t_max, seq
    let mut seq = 0usize;
    for m in &moves {
        if (m.z - layer_z).abs() > 0.05 {
            continue;
        }
        let mx = m.end.0 - m.start.0;
        let my = m.end.1 - m.start.1;
        let len = (mx * mx + my * my).sqrt();
        seq += 1;
        // Infill lines on the 20 mm cube are many millimetres long; the
        // contour connectors between lines are one spacing (~0.44 mm) long.
        if len < 5.0 {
            continue;
        }
        let normal = 0.5 * ((m.start.0 + m.end.0) * nx + (m.start.1 + m.end.1) * ny);
        let t0 = m.start.0 * dx + m.start.1 * dy;
        let t1 = m.end.0 * dx + m.end.1 * dy;
        segments.push((normal, t0.min(t1), t0.max(t1), seq));
    }
    assert!(
        !segments.is_empty(),
        "population guard: deep-shell Internal solid infill block must contain infill segments"
    );
    for &(n_a, min_a, max_a, seq_a) in &segments {
        for &(n_b, min_b, max_b, seq_b) in &segments {
            if n_a + 0.2 < n_b && min_a <= max_b + 0.05 && min_b <= max_a + 0.05 && seq_a > seq_b {
                panic!(
                    "monotonic precedence violated: line at normal {n_a:.4} emitted at move {seq_a} \
                     after overlapping line at normal {n_b:.4} emitted at move {seq_b}"
                );
            }
        }
    }
    segments.len()
}

fn layer_index_for_z(z: f64) -> u32 {
    (((z - 0.2) / 0.2).round()).max(0.0) as u32
}

#[test]
fn internal_solid_holder_axis() {
    let scratch = scratch_dir();
    let model = scratch.join("cube_20x20x4.stl");
    write_cube_stl(&model);

    let default_cfg = scratch.join("default.json");
    write_config(&default_cfg, serde_json::json!({}));
    let default = slice(&model, &default_cfg, &scratch.join("default.gcode"));

    let internal_cfg = scratch.join("internal_monotonic.json");
    write_config(
        &internal_cfg,
        serde_json::json!({"internal_solid_fill_holder": "monotonic-infill"}),
    );
    let internal = slice(&model, &internal_cfg, &scratch.join("internal.gcode"));

    let top_cfg = scratch.join("top_monotonic.json");
    write_config(
        &top_cfg,
        serde_json::json!({"top_fill_holder": "monotonic-infill"}),
    );
    let top = slice(&model, &top_cfg, &scratch.join("top.gcode"));

    let default_blocks = type_blocks(&default);
    let internal_blocks = type_blocks(&internal);
    let top_blocks = type_blocks(&top);

    let default_internal = blocks_of(&default_blocks, "Internal solid infill");
    let internal_internal = blocks_of(&internal_blocks, "Internal solid infill");
    let top_internal = blocks_of(&top_blocks, "Internal solid infill");
    assert!(
        !default_internal.is_empty(),
        "population guard: default run must contain Internal solid infill blocks"
    );
    assert_eq!(
        default_internal.len(),
        internal_internal.len(),
        "internal solid blocks count must match default"
    );

    // Deep-shell internal-solid blocks reproduce monotonic precedence, and
    // differ from the default rectilinear output.
    let mut monotonic_blocks_checked = 0usize;
    let mut differing_blocks = 0usize;
    for (index, (block, default_block)) in internal_internal
        .iter()
        .zip(default_internal.iter())
        .enumerate()
    {
        let moves = decode_extruding_moves(block);
        let Some(first) = moves.first() else {
            continue;
        };
        let layer_z = first.z;
        let layer_index = layer_index_for_z(layer_z);
        // Deep-shell layers are those below the top 4 shell layers (layers
        // 0..=15 on a 20-layer cube; bottom shell layers 0..=3 have
        // Internal solid for depth>=1).
        if layer_index == 0 {
            continue;
        }
        let _ = index;
        let segments = assert_monotonic_precedence(block, layer_z, layer_index);
        monotonic_blocks_checked += 1;
        if segments > 0 && *block != *default_block {
            differing_blocks += 1;
        }
    }
    assert!(
        monotonic_blocks_checked > 0,
        "population guard: deep-shell Internal solid infill blocks checked"
    );
    assert!(
        differing_blocks > 0,
        "monotonic internal-solid holder must change the deep-shell block ordering"
    );

    // Exposed ;TYPE:Top surface blocks keep rectilinear-infill geometry
    // byte-identical to the default run. E tokens are dropped because the
    // emitter's relative-E rounding carries a sub-1e-4 residue from the
    // earlier layers' different extrusion totals; every coordinate, Z, and F
    // token is compared verbatim.
    let geometry_only = |block: &str| -> Vec<String> {
        block
            .lines()
            .map(|line| {
                line.split_whitespace()
                    .filter(|tok| !tok.starts_with('E'))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    let default_top = blocks_of(&default_blocks, "Top surface");
    let internal_top = blocks_of(&internal_blocks, "Top surface");
    let monotonic_top = blocks_of(&top_blocks, "Top surface");
    assert!(
        !default_top.is_empty(),
        "population guard: Top surface blocks"
    );
    assert_eq!(
        default_top
            .iter()
            .map(|b| geometry_only(b))
            .collect::<Vec<_>>(),
        internal_top
            .iter()
            .map(|b| geometry_only(b))
            .collect::<Vec<_>>(),
        "top-surface geometry blocks must stay byte-identical under the internal-solid holder"
    );
    assert_ne!(
        default_top
            .iter()
            .map(|b| geometry_only(b))
            .collect::<Vec<_>>(),
        monotonic_top
            .iter()
            .map(|b| geometry_only(b))
            .collect::<Vec<_>>(),
        "top_fill_holder = monotonic-infill must change the top-surface geometry"
    );

    // With top_fill_holder = monotonic-infill alone, internal-solid blocks are
    // byte-identical to the default run's.
    assert_eq!(
        default_internal, top_internal,
        "top_fill_holder alone must leave Internal solid infill blocks identical to default"
    );
}
