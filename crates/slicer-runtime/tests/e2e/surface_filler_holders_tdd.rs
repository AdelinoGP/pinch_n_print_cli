#![allow(missing_docs)]
//! Packet 14 AC-13 and AC-14: surface filler holder selection drives emission
//! and order-locked concentric fill survives linker and optimizer.

use pnp_cli_locator::pnp_cli_bin;
use slicer_core::shortest_path::chain_points;
use slicer_ir::Point2;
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
        .join("surface_filler_holders_e2e");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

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
        "sparse_infill_density": 20,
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

#[derive(Clone, Copy)]
struct Move {
    start: (f64, f64),
    end: (f64, f64),
}

fn decode_extruding_moves(block: &str) -> Vec<Move> {
    let mut moves = Vec::new();
    let mut pos = (0.0f64, 0.0f64);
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
        for tok in line.split_whitespace() {
            if tok.len() < 2 {
                continue;
            }
            match tok.as_bytes()[0] {
                b'X' => x = tok_val(tok),
                b'Y' => y = tok_val(tok),
                b'E' => e = tok_val(tok),
                _ => {}
            }
        }
        let new_pos = (x.unwrap_or(pos.0), y.unwrap_or(pos.1));
        if let Some(e_val) = e {
            let delta = if relative_e { e_val } else { e_val - last_e };
            last_e = e_val;
            if delta > 0.0 && line.starts_with("G1") {
                moves.push(Move {
                    start: pos,
                    end: new_pos,
                });
            }
        }
        pos = new_pos;
    }
    moves
}

/// Split a block's extruding moves into continuous loops, breaking whenever
/// the next move does not begin at the previous move's end (a travel).
fn decode_loops(block: &str) -> Vec<Vec<(f64, f64)>> {
    let mut loops: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    let mut prev_end: Option<(f64, f64)> = None;
    for m in decode_extruding_moves(block) {
        let continues = prev_end
            .is_some_and(|p| (p.0 - m.start.0).abs() < 1e-3 && (p.1 - m.start.1).abs() < 1e-3);
        if !continues {
            if !current.is_empty() {
                loops.push(std::mem::take(&mut current));
            }
            current.push(m.start);
        }
        current.push(m.end);
        prev_end = Some(m.end);
    }
    if !current.is_empty() {
        loops.push(current);
    }
    loops
}

fn signed_area(points: &[(f64, f64)]) -> f64 {
    let mut twice = 0.0;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        twice += a.0 * b.1 - b.0 * a.1;
    }
    twice / 2.0
}

const SLUGS: [&str; 6] = [
    "monotonicline-infill",
    "alignedrectilinear-infill",
    "concentric-infill",
    "hilbert-curve-infill",
    "archimedean-chords-infill",
    "octagram-spiral-infill",
];

#[test]
fn ac13_surface_filler_holder_selection_drives_top_emission() {
    let scratch = scratch_dir();
    let model = scratch.join("cube_20x20x4.stl");
    write_cube_stl(&model);
    let default_cfg = scratch.join("default.json");
    write_config(&default_cfg, serde_json::json!({}));
    let default = slice(&model, &default_cfg, &scratch.join("default.gcode"));
    let default_blocks = type_blocks(&default);
    let default_top = blocks_of(&default_blocks, "Top surface");
    let default_internal = blocks_of(&default_blocks, "Internal solid infill");
    assert!(
        !default_top.is_empty(),
        "population guard: default Top surface"
    );
    assert!(
        !default_internal.is_empty(),
        "population guard: default Internal solid infill"
    );

    // Bounds of the whole cube footprint from default extrusion moves.
    let mut min_x = f64::MAX;
    let mut max_x = f64::MIN;
    let mut min_y = f64::MAX;
    let mut max_y = f64::MIN;
    for m in decode_extruding_moves(&default) {
        for (x, y) in [m.start, m.end] {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }

    for slug in SLUGS {
        let cfg = scratch.join(format!("top_{slug}.json"));
        write_config(&cfg, serde_json::json!({"top_fill_holder": slug}));
        let gcode = slice(&model, &cfg, &scratch.join(format!("top_{slug}.gcode")));
        let blocks = type_blocks(&gcode);
        let top = blocks_of(&blocks, "Top surface");
        let internal = blocks_of(&blocks, "Internal solid infill");
        assert!(!top.is_empty(), "{slug}: top surface emits blocks");
        let top_moves: Vec<Move> = top.iter().flat_map(|b| decode_extruding_moves(b)).collect();
        assert!(!top_moves.is_empty(), "{slug}: top emits extrusions");
        for m in &top_moves {
            for (x, y) in [m.start, m.end] {
                assert!(
                    x >= min_x - 0.01
                        && x <= max_x + 0.01
                        && y >= min_y - 0.01
                        && y <= max_y + 0.01,
                    "{slug}: top extrusion ({x},{y}) outside cube top region"
                );
            }
        }
        let default_points: Vec<(i64, i64)> = default_top
            .iter()
            .flat_map(|b| {
                decode_extruding_moves(b)
                    .into_iter()
                    .flat_map(|m| [m.start, m.end])
                    .map(|(x, y)| ((x * 10_000.0).round() as i64, (y * 10_000.0).round() as i64))
            })
            .collect();
        let new_points: Vec<(i64, i64)> = top
            .iter()
            .flat_map(|b| {
                decode_extruding_moves(b)
                    .into_iter()
                    .flat_map(|m| [m.start, m.end])
                    .map(|(x, y)| ((x * 10_000.0).round() as i64, (y * 10_000.0).round() as i64))
            })
            .collect();
        assert_ne!(
            default_points, new_points,
            "{slug}: top-surface geometry must differ from the default holder"
        );
        assert_eq!(
            default_internal, internal,
            "{slug}: Internal solid infill blocks must stay byte-identical to default"
        );
    }
}

#[test]
fn ac14_concentric_order_locked_fill_survives_linker_and_optimizer() {
    let scratch = scratch_dir();
    let model = scratch.join("cube_20x20x4.stl");
    write_cube_stl(&model);
    let default_cfg = scratch.join("default_ac14.json");
    write_config(&default_cfg, serde_json::json!({}));
    let default = slice(&model, &default_cfg, &scratch.join("default_ac14.gcode"));
    let concentric_cfg = scratch.join("concentric.json");
    write_config(
        &concentric_cfg,
        serde_json::json!({"top_fill_holder": "concentric-infill"}),
    );
    let concentric = slice(&model, &concentric_cfg, &scratch.join("concentric.gcode"));

    let default_blocks = type_blocks(&default);
    let concentric_blocks = type_blocks(&concentric);
    let default_sparse = blocks_of(&default_blocks, "Sparse infill");
    let concentric_sparse = blocks_of(&concentric_blocks, "Sparse infill");
    assert_eq!(
        default_sparse, concentric_sparse,
        "Sparse infill blocks must be byte-identical (ADR-0063 carve no-op on sparse)"
    );

    let top_blocks = blocks_of(&concentric_blocks, "Top surface");
    assert!(
        !top_blocks.is_empty(),
        "population guard: concentric top blocks"
    );
    // The top surface is one expolygon per layer. Its emitted loops must
    // appear in chain_points order of their first points, and every loop must
    // keep the same winding (no reversal by optimizer/linker).
    let mut orders_checked = 0usize;
    for block in &top_blocks {
        let loops = decode_loops(block);
        if loops.len() < 2 {
            continue;
        }
        let areas: Vec<f64> = loops.iter().map(|l| signed_area(l)).collect();
        let positive = areas.iter().filter(|a| **a > 0.0).count();
        assert!(
            positive == 0 || positive == areas.len(),
            "concentric top loops must keep one winding (no loop reversed)"
        );
        let first_points: Vec<Point2> = loops
            .iter()
            .map(|l| Point2::from_mm(l[0].0 as f32, l[0].1 as f32))
            .collect();
        let order = chain_points(&first_points, None);
        let reordered: Vec<Point2> = order.iter().map(|&i| first_points[i]).collect();
        let forward = first_points == reordered;
        let reversed = first_points.iter().rev().eq(reordered.iter());
        assert!(
            forward || reversed,
            "G-code loop sequence must preserve chain_points order (up to tie reversal)"
        );
        orders_checked += 1;
    }
    assert!(
        orders_checked > 0,
        "population guard: top-layer loop order checked on at least one layer"
    );
}

fn write_annulus_cube_stl(path: &Path) {
    let outer = 10.0_f64;
    let inner = 3.0_f64;
    let z0 = 0.0_f64;
    let z1 = 4.0_f64;
    let corners = |h: f64, z: f64| [[-h, -h, z], [h, -h, z], [h, h, z], [-h, h, z]];
    let ob = corners(outer, z0);
    let ot = corners(outer, z1);
    let ib = corners(inner, z0);
    let it = corners(inner, z1);
    let mut tris: Vec<[[f64; 3]; 3]> = Vec::new();
    for k in 0..4 {
        let n = (k + 1) % 4;
        // Top ring (+z): outer CCW with the hole as the inner boundary.
        tris.push([ot[k], ot[n], it[n]]);
        tris.push([ot[k], it[n], it[k]]);
        // Bottom ring (-z).
        tris.push([ob[k], ib[n], ob[n]]);
        tris.push([ob[k], ib[k], ib[n]]);
        // Outer walls point away from the prism.
        tris.push([ob[k], ob[n], ot[n]]);
        tris.push([ob[k], ot[n], ot[k]]);
        // Inner walls point toward the hole centre.
        tris.push([ib[k], it[k], it[n]]);
        tris.push([ib[k], it[n], ib[n]]);
    }
    let mut s = String::from("solid annulus_cube\n");
    for t in tris {
        s.push_str("facet normal 0 0 0\nouter loop\n");
        for v in t {
            s.push_str(&format!("vertex {} {} {}\n", v[0], v[1], v[2]));
        }
        s.push_str("endloop\nendfacet\n");
    }
    s.push_str("endsolid annulus_cube\n");
    std::fs::write(path, s).expect("write annulus cube STL");
}

fn last_layer_segment(gcode: &str) -> String {
    let lines: Vec<&str> = gcode.lines().collect();
    let start = lines
        .iter()
        .rposition(|line| line.trim_start().starts_with(";LAYER_CHANGE"))
        .unwrap_or(0);
    lines[start..].join("\n")
}

fn top_layer_paths(gcode: &str) -> Vec<Vec<(f64, f64)>> {
    let layer = last_layer_segment(gcode);
    let blocks = type_blocks(&layer);
    let mut paths = Vec::new();
    for block in blocks_of(&blocks, "Top surface") {
        for path in decode_loops(block) {
            paths.push(path);
        }
    }
    paths
}

fn assert_paths_reversed_equal(
    actual: &[Vec<(f64, f64)>],
    expected: &[Vec<(f64, f64)>],
    label: &str,
) {
    assert_eq!(actual.len(), expected.len(), "{label}: path count");
    for (index, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        assert_eq!(got.len(), want.len(), "{label}: path {index} length");
        for (a, b) in got.iter().zip(want.iter()) {
            assert!(
                (a.0 - b.0).abs() <= 0.003 && (a.1 - b.1).abs() <= 0.003,
                "{label}: path {index} point {a:?} != {b:?}"
            );
        }
    }
}

/// AC-11 (G-code half): on the annulus cube the locked archimedean top
/// block survives the linker and `path-optimization-default` in module order
/// and direction. Module `Inward` is the exact reverse of the `Outward`
/// fragment sequence with every fragment reversed (canonical
/// `FillPlanePath::_fill_surface_single` restore_source_path_order branch),
/// so decoding the last-layer `;TYPE:Top surface` extrusions must preserve
/// that relation with no reorder or reversal introduced downstream.
#[test]
fn ac11_archimedean_fill_order_survives_linker_and_optimizer_in_gcode() {
    let scratch = scratch_dir();
    let model = scratch.join("annulus_cube_20x20x4_hole6.stl");
    write_annulus_cube_stl(&model);
    let outward_cfg = scratch.join("annulus_outward.json");
    write_config(
        &outward_cfg,
        serde_json::json!({
            "top_fill_holder": "archimedean-chords-infill",
            "top_surface_fill_order": "outward",
        }),
    );
    let inward_cfg = scratch.join("annulus_inward.json");
    write_config(
        &inward_cfg,
        serde_json::json!({
            "top_fill_holder": "archimedean-chords-infill",
            "top_surface_fill_order": "inward",
        }),
    );
    let outward = slice(&model, &outward_cfg, &scratch.join("annulus_outward.gcode"));
    let inward = slice(&model, &inward_cfg, &scratch.join("annulus_inward.gcode"));
    let outward_paths = top_layer_paths(&outward);
    let inward_paths = top_layer_paths(&inward);
    assert!(
        outward_paths.len() >= 3,
        "population guard: annulus top layer has fragments, got {}",
        outward_paths.len()
    );
    assert!(
        inward_paths.len() == outward_paths.len(),
        "top-layer fragment count must survive downstream: outward {} vs inward {}",
        outward_paths.len(),
        inward_paths.len()
    );
    let expected_inward: Vec<Vec<(f64, f64)>> = outward_paths
        .iter()
        .rev()
        .map(|path| path.iter().rev().copied().collect())
        .collect();
    assert_paths_reversed_equal(
        &inward_paths,
        &expected_inward,
        "inward vs reversed outward",
    );
}
