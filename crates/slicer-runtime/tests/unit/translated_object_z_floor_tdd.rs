//! WORLD-Z: a Z-translated object is planned and sliced in one world frame.
//!
//! The runtime hands `layer-planner-default` each object's world top
//! `world_z_extent.1` as its height (`resolve_runtime_scopes`,
//! `crates/slicer-runtime/src/run.rs`), matching canonical: `PrintObject`
//! keeps the instance Z translation in its slicing transform (`PrintApply.cpp`
//! resets only XY) and sizes the stack from `ModelObject::max_z()`. A closed
//! 1 mm cube floating at world Z [10, 11] (a project 3MF keeps its authored
//! Z) is therefore planned from the bed up to 11.0, and `PrePass::Slice`, which
//! cuts world-space geometry, finds the cube on exactly the five planes whose
//! sample Z lies inside [10, 11].
//!
//! Regression input: the old extent-based height (`z_max - z_min` = 1.0)
//! schedules five tops at 0.2..1.0, where the floating cube has no geometry,
//! so every slice is empty.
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
/// Analytic schedule up to the world top 11.0 with `first_layer_height =
/// layer_height = 0.2`: tops `0.2 * k` kept while `top - 0.1 < 11.0`.
const EXPECTED_TOP_COUNT: usize = 55;
/// The tops whose sample plane (`top - 0.1`) lies inside the cube's [10, 11].
const EXPECTED_GEOMETRY_TOPS: [f32; 5] = [10.2, 10.4, 10.6, 10.8, 11.0];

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

/// The production planner's global layer tops for `mesh`, in Z order, and the
/// tops of the committed slices that carry the object's polygons.
fn planned_and_sliced_tops(mesh: Arc<MeshIR>) -> (Vec<f32>, Vec<f32>) {
    let context = prepare_prepass_context(
        mesh,
        global_config(),
        Vec::new(),
        &[core_modules_dir()],
        true,
        false,
    )
    .expect("prepare_prepass_context must plan the translated object");
    let tops: Vec<f32> = context
        .plan
        .global_layers
        .iter()
        .map(|layer| layer.z)
        .collect();
    let slices = context
        .blackboard
        .slice_ir()
        .expect("PrePass::Slice commits a SliceIR per planned layer");
    assert_eq!(
        slices.len(),
        tops.len(),
        "precondition: one committed slice per planned layer"
    );
    let with_geometry = slices
        .iter()
        .filter(|slice| {
            slice
                .regions
                .iter()
                .any(|region| region.object_id == OBJECT_ID && !region.polygons.is_empty())
        })
        .map(|slice| slice.z)
        .collect();
    (tops, with_geometry)
}

fn assert_tops_close(actual: &[f32], expected: &[f32], path: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{path}: got {actual:?}, expected {expected:?}"
    );
    for (index, (value, want)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (value - want).abs() < 1.0e-4,
            "{path}: entry {index} must be {want}, got {value} (full {actual:?})"
        );
    }
}

/// AC: a floating object is planned up to its world top and sliced where its
/// geometry is.
///
/// The plan spans 0.2..11.0 in 0.2 mm steps, and only the five planes inside
/// the cube's world range carry polygons. The old extent-based height plans
/// five tops at 0.2..1.0, all of which slice to nothing.
#[test]
fn translated_object_plan_and_slices_share_the_world_frame() {
    let (tops, with_geometry) = planned_and_sliced_tops(translated_cube_mesh());

    assert_eq!(
        tops.len(),
        EXPECTED_TOP_COUNT,
        "the stack runs from the bed to the world top 11.0; got {tops:?}"
    );
    assert!((tops[0] - 0.2).abs() < 1.0e-5, "first top {}", tops[0]);
    assert!(
        (tops[EXPECTED_TOP_COUNT - 1] - 11.0).abs() < 1.0e-4,
        "last top must be the world top 11.0, got {}",
        tops[EXPECTED_TOP_COUNT - 1]
    );
    assert_tops_close(
        &with_geometry,
        &EXPECTED_GEOMETRY_TOPS,
        "slices carrying the floating cube",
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
