//! WORLD-Z: a Z-translated object is planned bed-relative, not at its world Z.
//!
//! The runtime derives each object's planning height from
//! `world_z_extent.1 - world_z_extent.0` (`resolve_runtime_scopes`,
//! `crates/slicer-runtime/src/run.rs`), and `layer-planner-default` emits tops
//! `f, f + h, …` while the layer's midpoint stays below that height. A closed
//! 1 mm cube floating at world Z [10, 11] therefore plans the same five tops it
//! would get on the bed: `[0.2, 0.4, 0.6, 0.8, 1.0]`. No print top is anywhere
//! near 10, so the old "layer floor is anchored to the object's world Z
//! minimum" premise is false in production.
//!
//! Regression input: an object height taken from `z_max` (11.0) instead of
//! `z_max - z_min` (1.0) schedules 55 tops.
//!
//! Verification: `cargo test -p slicer-runtime --test unit -- translated_object_z_floor_tdd::`

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, Transform3d,
};
use slicer_model_io::loader::object_world_z_extent;
use slicer_runtime::run::prepare_prepass_context;

const OBJECT_ID: &str = "translated-cube";
/// Analytic schedule for a 1 mm object with `first_layer_height = layer_height =
/// 0.2`: tops `f, f + h, …` kept while `top - 0.5 * step < 1.0`.
const EXPECTED_TOPS: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn global_config() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        (
            "initial_layer_print_height".to_string(),
            ConfigValue::Float(0.2),
        ),
        ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        (
            "wall_generator".to_string(),
            ConfigValue::String("classic".to_string()),
        ),
        ("enable_support".to_string(), ConfigValue::Bool(false)),
        ("sparse_infill_density".to_string(), ConfigValue::Float(0.2)),
    ])
}

/// A closed 1 mm cube translated +10 mm in Z by a real identity-diagonal
/// matrix. `object_world_z_extent` treats an all-zero matrix as identity, so a
/// `[0.0; 16]` base with only `m[14]` set would silently drop the translation.
fn translated_cube_mesh() -> Arc<MeshIR> {
    let mut matrix = [0.0_f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    // Column-major: index 14 is the Z translation (col 3, row 2).
    matrix[14] = 10.0;

    let object = ObjectMesh {
        id: OBJECT_ID.to_string(),
        mesh: unit_cube_its(),
        transform: Transform3d { matrix },
        ..Default::default()
    };
    let extent = object_world_z_extent(&object);
    assert_eq!(
        extent,
        Some((10.0, 11.0)),
        "precondition: the +10 mm translation must give world Z extent [10, 11]"
    );

    Arc::new(MeshIR {
        objects: vec![ObjectMesh {
            world_z_extent: extent,
            ..object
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

/// The production planner's global layer tops for `mesh`, in Z order.
fn planned_tops(mesh: Arc<MeshIR>) -> Vec<f32> {
    let context = prepare_prepass_context(
        mesh,
        global_config(),
        Vec::new(),
        &[core_modules_dir()],
        true,
        false,
    )
    .expect("prepare_prepass_context must plan the translated object");
    context
        .plan
        .global_layers
        .iter()
        .map(|layer| layer.z)
        .collect()
}

fn assert_literal_schedule(actual: &[f32], expected: &[f32], path: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{path}: schedule length must match the literal fixture schedule; \
         got {actual:?}, expected {expected:?}"
    );
    let observed = actual;
    for (index, (value, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (value - expected).abs() < 1.0e-5,
            "{path}: layer {index} top must be {expected}, got {value} \
             (full schedule {observed:?})"
        );
    }
}

/// AC: the plan for a floating object is bed-relative.
///
/// The 1 mm cube sits at world Z 10..11, yet the real planner schedules five
/// 0.2 mm tops starting at the first layer height. Reading the object height
/// from its world `z_max` would produce 55 tops and fail the length assertion.
#[test]
fn translated_object_plan_is_bed_relative() {
    let tops = planned_tops(translated_cube_mesh());

    assert_literal_schedule(&tops, &EXPECTED_TOPS, "translated object plan");
    assert!(
        (tops[0] - 0.2).abs() < 1.0e-5,
        "global_layers[0].z must be the first layer height 0.2, got {}",
        tops[0]
    );
    assert!(
        tops.iter().all(|z| *z < 10.0),
        "no planned top may sit at the object's world Z (>= 10.0); got {tops:?}"
    );
}

/// Closed 1 mm unit cube: 8 vertices, 12 triangles.
fn unit_cube_its() -> IndexedTriangleSet {
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 1.0,
                y: 1.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
            Point3 {
                x: 1.0,
                y: 0.0,
                z: 1.0,
            },
            Point3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            Point3 {
                x: 0.0,
                y: 1.0,
                z: 1.0,
            },
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, // -Z
            4, 5, 6, 4, 6, 7, // +Z
            0, 1, 5, 0, 5, 4, // -Y
            2, 3, 7, 2, 7, 6, // +Y
            0, 4, 7, 0, 7, 3, // -X
            1, 2, 6, 1, 6, 5, // +X
        ],
    }
}
