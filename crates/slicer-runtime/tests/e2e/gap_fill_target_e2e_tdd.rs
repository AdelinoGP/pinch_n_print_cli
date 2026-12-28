#![allow(missing_docs)]
//! Packet 63 (AC-9): end-to-end `gap_fill_target` proof through the real CLI.
//!
//! Slices an in-test-generated five-point star prism (M1: outer radius 15 mm,
//! inner radius 6 mm, height 3 mm) with `wall_generator = "arachne"` — so no
//! wall-side `Gap infill` can appear and every `;TYPE:Gap infill` block is the
//! fill-side pass this packet adds — and asserts:
//!
//! - `nowhere` emits zero blocks (the canonical default, and a default-config
//!   slice must not move);
//! - `everywhere` emits at least one, including on a layer that carries
//!   `;TYPE:Internal solid infill` but neither top nor bottom surface;
//! - `topbottom` emits at least one, and every layer carrying gap fill also
//!   carries a top or bottom surface;
//! - the `CONFIG_BLOCK` carries the effective `gap_fill_target` (the deleted
//!   padding twin used to print `nowhere` unconditionally).
//!
//! If the fixture produces no gap fill the model proportions and shell count
//! may be adjusted — never the assertions.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use crate::common::slicer_cache::test_artifact_path;
use pnp_cli_locator::pnp_cli_bin;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root canonicalize")
}

fn core_modules_dir() -> PathBuf {
    repo_root().join("modules").join("core-modules")
}

/// Five-point star prism, outer radius 15 mm, inner radius 6 mm, height 3 mm.
///
/// Written as ASCII STL (deterministic vertex order, fixed 6-decimal
/// formatting) into the test artifact directory.
fn star_stl_path() -> PathBuf {
    let path = test_artifact_path("pkt63_gap_fill_star.stl");
    if path.exists() {
        return path;
    }
    let outer: f32 = 15.0;
    let inner: f32 = 6.0;
    let height: f32 = 3.0;
    let mut ring: Vec<(f32, f32)> = Vec::with_capacity(10);
    for index in 0..10 {
        let angle = std::f32::consts::PI / 2.0 + std::f32::consts::TAU * index as f32 / 10.0;
        let radius = if index % 2 == 0 { outer } else { inner };
        ring.push((radius * angle.cos(), radius * angle.sin()));
    }
    let mut text = String::new();
    let mut triangle = |a: (f32, f32, f32), b: (f32, f32, f32), c: (f32, f32, f32)| {
        text.push_str("  facet normal 0.000000 0.000000 0.000000\n    outer loop\n");
        for (x, y, z) in [a, b, c] {
            text.push_str(&format!("      vertex {x:.6} {y:.6} {z:.6}\n"));
        }
        text.push_str("    endloop\n  endfacet\n");
    };
    // Side walls (counter-clockwise ring, outward normals).
    for index in 0..ring.len() {
        let (x0, y0) = ring[index];
        let (x1, y1) = ring[(index + 1) % ring.len()];
        triangle((x0, y0, 0.0), (x1, y1, 0.0), (x1, y1, height));
        triangle((x0, y0, 0.0), (x1, y1, height), (x0, y0, height));
    }
    // Caps: fan from the first vertex. The bottom is reversed for outward
    // winding; both are coplanar fans, which the slicer accepts.
    for index in 1..ring.len() - 1 {
        let (x1, y1) = ring[index];
        let (x2, y2) = ring[index + 1];
        triangle(
            (ring[0].0, ring[0].1, height),
            (x1, y1, height),
            (x2, y2, height),
        );
        triangle((ring[0].0, ring[0].1, 0.0), (x2, y2, 0.0), (x1, y1, 0.0));
    }
    std::fs::create_dir_all(path.parent().expect("artifact dir")).expect("create artifact dir");
    std::fs::write(&path, format!("solid star\n{text}endsolid star\n")).expect("write star stl");
    path
}

fn config_path(target: &str) -> PathBuf {
    let path = test_artifact_path(&format!("pkt63_gap_fill_{target}.json"));
    let json = format!(
        r#"{{
  "wall_generator": "arachne",
  "top_shell_layers": 4,
  "bottom_shell_layers": 4,
  "layer_height": 0.2,
  "initial_layer_print_height": 0.2,
  "gap_fill_target": "{target}"
}}
"#
    );
    std::fs::create_dir_all(path.parent().expect("config dir")).expect("create config dir");
    std::fs::write(&path, json).expect("write config");
    path
}

fn slice_star(target: &str) -> String {
    let output = test_artifact_path(&format!("pkt63_gap_fill_{target}.gcode"));
    let _ = std::fs::remove_file(&output);
    let bin = pnp_cli_bin();
    assert!(bin.exists(), "pnp_cli not built at {}", bin.display());
    let proc = Command::new(&bin)
        .args(["slice", "--model"])
        .arg(star_stl_path())
        .args(["--output"])
        .arg(&output)
        .args(["--config"])
        .arg(config_path(target))
        .args(["--module-dir"])
        .arg(core_modules_dir())
        .output()
        .expect("pnp_cli should execute");
    assert!(
        proc.status.success(),
        "pnp_cli slice failed for gap_fill_target = {target}: {}",
        String::from_utf8_lossy(&proc.stderr)
    );
    std::fs::read_to_string(&output).expect("read gcode")
}

/// One parsed G-code layer: the `;TYPE:` labels it carries and whether it has
/// a `;TYPE:Gap infill` block.
#[derive(Debug, Default)]
struct LayerTypes {
    labels: BTreeSet<String>,
    gap_infill: bool,
}

fn parse_layers(gcode: &str) -> Vec<LayerTypes> {
    let mut layers: Vec<LayerTypes> = Vec::new();
    let mut current: Option<LayerTypes> = None;
    for line in gcode.lines() {
        let line = line.trim();
        if line == ";LAYER_CHANGE" {
            if let Some(layer) = current.take() {
                layers.push(layer);
            }
            current = Some(LayerTypes::default());
            continue;
        }
        let Some(layer) = current.as_mut() else {
            continue;
        };
        if let Some(label) = line.strip_prefix(";TYPE:") {
            layer.labels.insert(label.trim().to_string());
            if label.trim() == "Gap infill" {
                layer.gap_infill = true;
            }
        }
    }
    if let Some(layer) = current {
        layers.push(layer);
    }
    layers
}

fn config_block_value(gcode: &str, key: &str) -> Option<String> {
    let needle = format!("; {key} = ");
    gcode
        .lines()
        .find_map(|line| line.strip_prefix(&needle).map(str::trim).map(str::to_owned))
}

/// 20 x 20 x 4 mm cube written as ASCII STL into the test artifact directory.
fn cube_stl_path() -> PathBuf {
    let path = test_artifact_path("pkt63_gap_fill_cube20.stl");
    if path.exists() {
        return path;
    }
    let s = 20.0_f32;
    let h = 4.0_f32;
    let v = [
        (0.0, 0.0, 0.0),
        (s, 0.0, 0.0),
        (s, s, 0.0),
        (0.0, s, 0.0),
        (0.0, 0.0, h),
        (s, 0.0, h),
        (s, s, h),
        (0.0, s, h),
    ];
    let faces = [
        (0, 1, 2),
        (0, 2, 3),
        (4, 5, 6),
        (4, 6, 7),
        (0, 1, 5),
        (0, 5, 4),
        (1, 2, 6),
        (1, 6, 5),
        (2, 3, 7),
        (2, 7, 6),
        (3, 0, 4),
        (3, 4, 7),
    ];
    let mut text = String::from("solid cube\n");
    for (a, b, c) in faces {
        text.push_str("  facet normal 0.000000 0.000000 0.000000\n    outer loop\n");
        for index in [a, b, c] {
            let (x, y, z) = v[index];
            text.push_str(&format!("      vertex {x:.6} {y:.6} {z:.6}\n"));
        }
        text.push_str("    endloop\n  endfacet\n");
    }
    text.push_str("endsolid cube\n");
    std::fs::create_dir_all(path.parent().expect("artifact dir")).expect("create artifact dir");
    std::fs::write(&path, text).expect("write cube stl");
    path
}

fn cube_config_path() -> PathBuf {
    let path = test_artifact_path("pkt63_gap_fill_cube_everywhere.json");
    let json = r#"{
  "wall_generator": "arachne",
  "top_shell_layers": 2,
  "bottom_shell_layers": 2,
  "layer_height": 0.2,
  "initial_layer_print_height": 0.2,
  "sparse_infill_density": 20,
  "line_width": 0.4,
  "outer_wall_line_width": 0.4,
  "inner_wall_line_width": 0.4,
  "initial_layer_line_width": 0.4,
  "top_surface_line_width": 0.4,
  "internal_solid_infill_line_width": 0.4,
  "brim_width": 0,
  "skirt_loops": 0,
  "gap_fill_target": "everywhere"
}
"#;
    std::fs::create_dir_all(path.parent().expect("config dir")).expect("create config dir");
    std::fs::write(&path, json).expect("write cube config");
    path
}

/// Regression for the Packet 63 visual-parity defect: a standard 20 mm cube's
/// solid fill uses canonical flow spacing (`width = spacing + h*(1 - PI/4)`),
/// so adjacent rows touch with no inter-line sliver for fill-side gap fill to
/// reconstruct. With `gap_fill_target = everywhere` active, a fully covered
/// solid cube must emit zero `Gap infill` blocks; pre-fix this emitted
/// thousands of sliver gap-fill moves on every solid layer.
#[test]
fn solid_cube_has_no_inter_line_gap_fill_e2e() {
    let output = test_artifact_path("pkt63_gap_fill_cube_everywhere.gcode");
    let _ = std::fs::remove_file(&output);
    let bin = pnp_cli_bin();
    assert!(bin.exists(), "pnp_cli not built at {}", bin.display());
    let proc = Command::new(&bin)
        .args(["slice", "--model"])
        .arg(cube_stl_path())
        .args(["--output"])
        .arg(&output)
        .args(["--config"])
        .arg(cube_config_path())
        .args(["--module-dir"])
        .arg(core_modules_dir())
        .output()
        .expect("pnp_cli should execute");
    assert!(
        proc.status.success(),
        "pnp_cli slice failed for the cube fixture: {}",
        String::from_utf8_lossy(&proc.stderr)
    );
    let gcode = std::fs::read_to_string(&output).expect("read gcode");
    assert_eq!(
        config_block_value(&gcode, "gap_fill_target").as_deref(),
        Some("everywhere"),
        "the cube regression must run with gap fill enabled"
    );
    let layers = parse_layers(&gcode);
    assert!(
        layers
            .iter()
            .any(|layer| layer.labels.contains("Top surface")),
        "cube fixture must emit Top surface layers"
    );
    assert!(
        layers
            .iter()
            .any(|layer| layer.labels.contains("Bottom surface")),
        "cube fixture must emit Bottom surface layers"
    );
    let gap_blocks = gcode
        .lines()
        .filter(|line| line.trim() == ";TYPE:Gap infill")
        .count();
    assert_eq!(
        gap_blocks, 0,
        "a fully covered 20 mm cube solid fill must leave no inter-line sliver gap fill, \
         got {gap_blocks} `;TYPE:Gap infill` blocks"
    );
}

#[test]
fn gap_fill_target_e2e() {
    // `nowhere` (the canonical default) emits no fill-side gap fill.
    let nowhere = slice_star("nowhere");
    let nowhere_layers = parse_layers(&nowhere);
    assert!(
        !nowhere_layers.is_empty(),
        "the star fixture must produce layers"
    );
    assert!(
        nowhere_layers.iter().all(|layer| !layer.gap_infill),
        "gap_fill_target = nowhere must emit zero `;TYPE:Gap infill` blocks"
    );
    assert_eq!(
        config_block_value(&nowhere, "gap_fill_target").as_deref(),
        Some("nowhere"),
        "CONFIG_BLOCK carries the effective value"
    );

    // `everywhere` reaches internal-solid-only layers.
    let everywhere = slice_star("everywhere");
    let everywhere_layers = parse_layers(&everywhere);
    let with_gap: Vec<&LayerTypes> = everywhere_layers
        .iter()
        .filter(|layer| layer.gap_infill)
        .collect();
    assert!(
        !with_gap.is_empty(),
        "gap_fill_target = everywhere must emit at least one `;TYPE:Gap infill` block"
    );
    assert!(
        with_gap.iter().any(|layer| {
            layer.labels.contains("Internal solid infill")
                && !layer.labels.contains("Top surface")
                && !layer.labels.contains("Bottom surface")
        }),
        "at least one internal-solid-only layer must carry fill-side gap fill: {:?}",
        with_gap
            .iter()
            .map(|layer| layer.labels.iter().cloned().collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        config_block_value(&everywhere, "gap_fill_target").as_deref(),
        Some("everywhere"),
        "the deleted padding twin would print `nowhere` here"
    );

    // `topbottom` stays on exposed surfaces.
    let topbottom = slice_star("topbottom");
    let topbottom_layers = parse_layers(&topbottom);
    let with_gap: Vec<&LayerTypes> = topbottom_layers
        .iter()
        .filter(|layer| layer.gap_infill)
        .collect();
    assert!(
        !with_gap.is_empty(),
        "gap_fill_target = topbottom must emit at least one `;TYPE:Gap infill` block"
    );
    for layer in with_gap {
        assert!(
            layer.labels.contains("Top surface") || layer.labels.contains("Bottom surface"),
            "`topbottom` may only gap-fill layers with a top or bottom surface: {:?}",
            layer.labels
        );
    }
    assert_eq!(
        config_block_value(&topbottom, "gap_fill_target").as_deref(),
        Some("topbottom")
    );
}
