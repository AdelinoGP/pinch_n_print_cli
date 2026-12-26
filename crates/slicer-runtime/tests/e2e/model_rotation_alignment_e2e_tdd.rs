//! AC-14: end-to-end model-rotation publication and infill alignment.

#![allow(missing_docs)]

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::MeshIR;
use slicer_runtime::{run_slice, SliceOutcome, SliceRunOptions};

fn workspace_root() -> PathBuf {
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by cargo test");
    PathBuf::from(manifest_dir)
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must be resolvable")
}

fn rotation_transform_deg(theta_deg: f64) -> String {
    let (s, c) = theta_deg.to_radians().sin_cos();
    format!("{c} {s} 0 {} {c} 0 0 0 1 0 0 0", -s)
}

fn write_3mf(path: &Path, producer_tagged: bool, theta_deg: f64) {
    let metadata = if producer_tagged {
        "  <metadata name=\"Application\">OrcaSlicer-2.3.0</metadata>\n"
    } else {
        ""
    };
    let vertices = [
        (80.0, 80.0, 0.0),
        (100.0, 80.0, 0.0),
        (100.0, 100.0, 0.0),
        (80.0, 100.0, 0.0),
        (80.0, 80.0, 3.0),
        (100.0, 80.0, 3.0),
        (100.0, 100.0, 3.0),
        (80.0, 100.0, 3.0),
    ];
    let triangles = [
        (0, 2, 1),
        (0, 3, 2),
        (4, 5, 6),
        (4, 6, 7),
        (0, 1, 5),
        (0, 5, 4),
        (2, 3, 7),
        (2, 7, 6),
        (0, 4, 7),
        (0, 7, 3),
        (1, 2, 6),
        (1, 6, 5),
    ];
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n{metadata}  <resources>\n    <object id=\"1\" type=\"model\">\n      <mesh>\n        <vertices>\n"
    );
    for (x, y, z) in vertices {
        xml.push_str(&format!(
            "          <vertex x=\"{x}\" y=\"{y}\" z=\"{z}\" />\n"
        ));
    }
    xml.push_str("        </vertices>\n        <triangles>\n");
    for (v1, v2, v3) in triangles {
        xml.push_str(&format!(
            "          <triangle v1=\"{v1}\" v2=\"{v2}\" v3=\"{v3}\" />\n"
        ));
    }
    let transform = rotation_transform_deg(theta_deg);
    xml.push_str(&format!(
        "        </triangles>\n      </mesh>\n    </object>\n  </resources>\n  <build>\n    <item objectid=\"1\" transform=\"{transform}\" />\n  </build>\n</model>\n"
    ));

    let mut zip_bytes = Vec::new();
    let cursor = Cursor::new(&mut zip_bytes);
    let mut zip_writer = zip::ZipWriter::new(cursor);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip_writer.start_file("3D/3dmodel.model", options).unwrap();
    zip_writer.write_all(xml.as_bytes()).unwrap();
    zip_writer.finish().unwrap();
    std::fs::write(path, &zip_bytes).expect("3mf must be writable");
}

fn write_config(dir: &Path, name: &str, align: bool) -> PathBuf {
    let body = serde_json::json!({
        "layer_height": 0.2,
        "initial_layer_print_height": 0.2,
        "nozzle_diameter": 0.4,
        "line_width": 0.45,
        "infill_direction": 0.0,
        "sparse_infill_density": 20.0,
        "sparse_fill_holder": "rectilinear-infill",
        "top_shell_layers": 1,
        "bottom_shell_layers": 1,
        "wall_loops": 1,
        "filament_diameter": 1.75,
        "align_infill_direction_to_model": align,
    });
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec(&body).expect("serialize config"))
        .expect("config must be writable");
    path
}

fn slice_options(root: &Path, mesh: MeshIR, config_path: PathBuf) -> SliceRunOptions {
    SliceRunOptions {
        mesh: Arc::new(mesh),
        model_label: String::from("model_rotation_alignment_e2e_tdd"),
        module_dirs: vec![root.join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_path: Some(config_path),
        ..Default::default()
    }
}

fn load(path: &Path) -> MeshIR {
    slicer_model_io::load_model(path).expect("synthetic 3MF must load")
}

fn slice(root: &Path, dir: &Path, label: &str, mesh: MeshIR, align: bool) -> SliceOutcome {
    let config = write_config(dir, &format!("{label}.json"), align);
    run_slice(slice_options(root, mesh, config)).expect("slice must succeed")
}

/// Length-weighted 1-degree modal direction (mod 180) of G1 extrusion moves
/// inside `;TYPE:Sparse infill` blocks.
fn modal_sparse_direction_deg(gcode: &str) -> f64 {
    let mut bins = [0.0_f64; 180];
    let mut in_sparse = false;
    let mut last: Option<(f64, f64)> = None;
    for raw in gcode.lines() {
        let line = raw.trim();
        if let Some(label) = line.strip_prefix(";TYPE:") {
            in_sparse = label.trim() == "Sparse infill";
            last = None;
            continue;
        }
        if line.starts_with(';') || line.is_empty() {
            continue;
        }
        if !in_sparse {
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(cmd) = words.next() else {
            continue;
        };
        if cmd != "G1" && cmd != "G01" {
            last = None;
            continue;
        }
        let (mut x, mut y, mut has_e) = (None, None, false);
        for word in words {
            let (code, value) = word.split_at(1);
            match code {
                "X" => x = value.parse::<f64>().ok(),
                "Y" => y = value.parse::<f64>().ok(),
                "E" => has_e = true,
                _ => {}
            }
        }
        if let Some((px, py)) = last {
            if let (Some(x), Some(y)) = (x, y) {
                if has_e {
                    let dx = x - px;
                    let dy = y - py;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len > 1e-6 {
                        let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
                        let bin = (angle.round() as usize) % 180;
                        bins[bin] += len;
                    }
                }
            }
        }
        if let (Some(x), Some(y)) = (x, y) {
            last = Some((x, y));
        } else {
            last = None;
        }
    }
    let total: f64 = bins.iter().sum();
    assert!(
        total > 1.0,
        "slicer must emit Sparse infill extrusion moves"
    );
    let best = bins
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(bin, _)| bin)
        .expect("non-empty histogram");
    // Refine inside the modal bin +-2 degrees with a length-weighted average.
    let mut sum = 0.0;
    let mut weight = 0.0;
    for offset in -2i32..=2 {
        let bin = (best as i32 + offset).rem_euclid(180) as usize;
        let angle = if offset < 0 && best == 0 {
            180.0 + offset as f64
        } else if offset > 0 && best == 179 {
            179.0 + offset as f64 - 180.0
        } else {
            best as f64 + offset as f64
        };
        sum += angle * bins[bin];
        weight += bins[bin];
    }
    (sum / weight).rem_euclid(180.0)
}

fn angular_diff_mod_180(a: f64, b: f64) -> f64 {
    let diff = (a - b).rem_euclid(180.0);
    diff.min(180.0 - diff)
}

fn assert_region_rotation(outcome: &SliceOutcome, expected: f64) {
    let map = outcome
        .region_map
        .as_ref()
        .expect("slice must commit a region map");
    let mut seen = 0usize;
    for plan in map.entries.values() {
        let config = map.config_for_raw(plan.config);
        assert!(
            (config.model_rotation_deg() - expected).abs() <= 1e-6,
            "every published region config must carry model_rotation_deg = {expected}, got {}",
            config.model_rotation_deg()
        );
        seen += 1;
    }
    assert!(seen > 0, "slice must publish at least one region config");
}

#[test]
fn model_rotation_alignment_end_to_end() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let tagged_path = dir.path().join("tagged_rotated.3mf");
    write_3mf(&tagged_path, true, 30.0);
    let tagged = load(&tagged_path);
    assert!(
        (tagged.objects[0].model_rotation_z_deg - 30.0).abs() <= 1e-6,
        "tagged 3MF must record its build-item rotation"
    );

    let on = slice(&root, dir.path(), "tagged_on", tagged.clone(), true);
    let off = slice(&root, dir.path(), "tagged_off", tagged, false);
    assert_region_rotation(&on, 30.0);
    assert_region_rotation(&off, 30.0);

    let dir_on = modal_sparse_direction_deg(&on.gcode_text);
    let dir_off = modal_sparse_direction_deg(&off.gcode_text);
    let expected = (dir_off + 30.0).rem_euclid(180.0);
    assert!(
        angular_diff_mod_180(dir_on, expected) <= 1.0,
        "aligned modal direction {dir_on} must equal unaligned {dir_off} + 30 = {expected} (mod 180)"
    );

    // Untagged 3MF: the loader bakes the item transform and records 0, so the
    // alignment switch must not change the modal direction.
    let untagged_path = dir.path().join("untagged_rotated.3mf");
    write_3mf(&untagged_path, false, 30.0);
    let untagged = load(&untagged_path);
    assert_eq!(untagged.objects[0].model_rotation_z_deg, 0.0);
    let untagged_on = slice(&root, dir.path(), "untagged_on", untagged.clone(), true);
    let untagged_off = slice(&root, dir.path(), "untagged_off", untagged, false);
    assert_region_rotation(&untagged_on, 0.0);
    assert_region_rotation(&untagged_off, 0.0);
    let untagged_on_dir = modal_sparse_direction_deg(&untagged_on.gcode_text);
    let untagged_off_dir = modal_sparse_direction_deg(&untagged_off.gcode_text);
    assert!(
        angular_diff_mod_180(untagged_on_dir, untagged_off_dir) <= 1.0,
        "untagged 3MF alignment on {untagged_on_dir} must equal off {untagged_off_dir}"
    );
}
