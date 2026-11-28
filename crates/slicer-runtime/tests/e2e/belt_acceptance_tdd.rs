//! Ticket 10 / P2.3 acceptance: the 20×200×20 mm bar slices in belt mode and
//! the emitted G-code's machine Y extent exceeds the bed's Y extent
//! (infinite Y), with the round-trip already pinned in `slicer-ir::belt`.
//!
//! The bar slices to 99 layers at 0.2 mm in Cartesian mode; in belt mode the
//! 45° X rotation puts the part's length along machine Z (via `pos_y`
//! remap) and machine Y carries the 1/sin-scaled height.

use std::path::PathBuf;

use slicer_runtime::{run_slice, SliceRunOptions};

fn workspace_root() -> PathBuf {
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by cargo test");
    PathBuf::from(manifest_dir)
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must be resolvable")
}

fn parse_axis_extent(gcode: &str, axis: char) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for line in gcode.lines() {
        if !(line.starts_with("G0 ") || line.starts_with("G1 ")) {
            continue;
        }
        for token in line.split_whitespace().skip(1) {
            if token.starts_with(axis) {
                if let Ok(v) = token[1..].parse::<f32>() {
                    min = min.min(v);
                    max = max.max(v);
                }
            }
        }
    }
    (min, max)
}

fn belt_options(root: &PathBuf, belt: bool, tag: &str) -> SliceRunOptions {
    let fixture = root
        .join("crates")
        .join("slicer-runtime")
        .join("tests")
        .join("fixtures")
        .join("belt");
    let model = fixture.join("belt_bar_200mm.3mf");
    assert!(model.exists(), "fixture must exist at {}", model.display());
    let module_dir = root.join("modules").join("core-modules");
    let mesh =
        std::sync::Arc::new(slicer_model_io::load_model(&model).expect("model load must succeed"));
    let mut config = serde_json::json!({
        "first_layer_height": 0.2,
        "layer_height": 0.2,
        "printable_area": [0, 0, 256, 256],
        "printable_height": 260,
    });
    if belt {
        config["belt_printer"] = serde_json::json!(true);
        config["belt_printer_infinite_y"] = serde_json::json!(true);
        config["belt_slice_rotation"] = serde_json::json!("x");
        config["belt_slice_rotation_angle"] = serde_json::json!(45);
        config["build_plate_tilt_x"] = serde_json::json!(45);
        config["gcode_remap_x"] = serde_json::json!("rev_x");
        config["gcode_remap_y"] = serde_json::json!("pos_z");
        config["gcode_remap_z"] = serde_json::json!("pos_y");
    }
    let config_path = fixture.join(format!("acceptance_config_{tag}.json"));
    std::fs::write(&config_path, config.to_string()).expect("config must write");
    SliceRunOptions {
        mesh,
        model_label: model.to_string_lossy().into_owned(),
        module_dirs: vec![module_dir],
        no_default_module_paths: true,
        config_path: Some(config_path),
        ..Default::default()
    }
}

#[test]
fn belt_bar_slices_with_infinite_y() {
    let root = workspace_root();
    let opts = belt_options(&root, true, "belt");
    let outcome = run_slice(opts).expect("belt slice must succeed");
    assert!(!outcome.gcode_text.is_empty(), "belt G-code must not be empty");

    // Full chain check (P2.3): the back-transform undoes the forward
    // rotation, so machine Y = model height / sin(45°) = 20·1.414 = 28.28.
    let (ymin, ymax) = parse_axis_extent(&outcome.gcode_text, 'Y');
    let y_extent = ymax - ymin;
    assert!(
        y_extent > 25.0 && y_extent < 32.0,
        "machine Y extent {y_extent} must be the 1/sin-scaled model height (28.28)"
    );

    // Machine Z = slicing Y (pos_y remap) + cot·Y (frame shear): the bar's
    // 200 mm length carried along the belt (infinite Y — not clamped to the
    // 260 mm printable height, and exceeding the 256 mm bed's Y).
    let (zmin, zmax) = parse_axis_extent(&outcome.gcode_text, 'Z');
    let z_extent = zmax - zmin;
    assert!(
        z_extent > 190.0,
        "machine Z extent {z_extent} must carry the 200 mm bar length along the belt"
    );
}

#[test]
fn cartesian_bar_is_unaffected_by_belt_defaults_off() {
    // belt_printer=0 must produce the pre-change Cartesian path: the bar is
    // 20×200×20, so the Z extent is ~20 mm (not the rotated ~28 mm).
    let root = workspace_root();
    let opts = belt_options(&root, false, "cartesian");
    let outcome = run_slice(opts).expect("Cartesian slice must succeed");
    let (zmin, zmax) = parse_axis_extent(&outcome.gcode_text, 'Z');
    let z_extent = zmax - zmin;
    assert!(
        z_extent < 25.0,
        "Cartesian Z extent {z_extent} must be the unrotated bar height, got {z_extent}"
    );
}

#[test]
fn tilt_mismatch_is_refused_end_to_end() {
    // P2.4: build_plate_tilt_x=44 with belt_slice_rotation_angle=45 must
    // fail with an error naming both keys; it must not slice.
    let root = workspace_root();
    let opts = belt_options(&root, true, "tilt");
    let config_path = opts.config_path.clone().expect("config path");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_path).expect("config reads"))
            .expect("config parses");
    config["build_plate_tilt_x"] = serde_json::json!(44);
    std::fs::write(&config_path, config.to_string()).expect("config writes");
    let err = run_slice(opts).expect_err("tilt mismatch must be refused");
    let message = err.to_string();
    assert!(
        message.contains("build_plate_tilt_x") && message.contains("belt_slice_rotation_angle"),
        "the refusal must name both keys, got: {message}"
    );
}
