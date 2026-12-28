#![allow(missing_docs)]

//! AC-N2: `spiral_mode = true` with `use_relative_e_distances = false` fails
//! validation before SpiralVase transition ramps execute.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, Transform3d,
};
use slicer_runtime::run::{run_slice, SliceRunOptions};
use slicer_runtime::SliceRunErrorKind;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn cube(extent: f32) -> IndexedTriangleSet {
    let point = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    IndexedTriangleSet {
        vertices: vec![
            point(0.0, 0.0, 0.0),
            point(extent, 0.0, 0.0),
            point(extent, extent, 0.0),
            point(0.0, extent, 0.0),
            point(0.0, 0.0, extent),
            point(extent, 0.0, extent),
            point(extent, extent, extent),
            point(0.0, extent, extent),
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

fn single_cube() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects: vec![ObjectMesh {
            id: "spiral-absolute-e".to_string(),
            mesh: cube(10.0),
            transform: Transform3d {
                matrix: [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ],
            },
            world_z_extent: Some((0.0, 10.0)),
            ..Default::default()
        }],
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 200.0,
                y: 200.0,
                z: 200.0,
            },
        },
        ..Default::default()
    })
}

#[test]
fn spiral_vase_modes_absolute_extrusion_is_rejected_before_ramps() {
    let error = run_slice(SliceRunOptions {
        mesh: single_cube(),
        model_label: "spiral-vase-modes-absolute-e".to_string(),
        module_dirs: vec![workspace_root().join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_overrides: HashMap::from([
            ("spiral_mode".to_string(), ConfigValue::Bool(true)),
            (
                "use_relative_e_distances".to_string(),
                ConfigValue::Bool(false),
            ),
        ]),
        ..SliceRunOptions::default()
    })
    .expect_err("spiral_mode with absolute extrusion must fail validation");
    assert_eq!(
        error.kind(),
        SliceRunErrorKind::ConfigResolution,
        "absolute-E rejection must be a config-resolution error"
    );
    let message = error.to_string();
    assert!(
        message.contains("spiral_mode") && message.contains("use_relative_e_distances"),
        "rejection must name spiral_mode and use_relative_e_distances, got {message}"
    );
}
