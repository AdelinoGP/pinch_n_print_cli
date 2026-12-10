//! WORLD-Z: non-identity transforms are planned from the world-space top.
//!
//! `resolve_runtime_scopes` (`crates/slicer-runtime/src/run.rs`) hands
//! `layer-planner-default` the object height `world_z_extent.1`, the world
//! top, so the plan is measured from the bed in the world frame
//! `PrePass::Slice` cuts in, whatever the transform does to the local geometry:
//!
//! - a 1 x 2 x 1 mm box rotated 90° about X and lifted 2 mm has world Z
//!   [0, 2] and schedules ten 0.2 mm tops,
//! - the identity unit cube schedules five,
//! - translating that cube +5 mm in Z schedules thirty tops up to 6.0
//!   (canonical sizes the stack from `ModelObject::max_z()` and keeps the Z
//!   translation in its slicing transform).
//!
//! Regression inputs: a height read from the object's local vertices (1.0 mm
//! for the rotated box, i.e. 5 tops instead of 10) and the old extent height
//! (`z_max - z_min`) that plans the translated cube at 0.2..1.0, below its
//! geometry.
//!
//! Verification: `cargo test -p slicer-runtime --test unit -- transformed_model_world_z_tdd::`

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, Transform3d,
};
use slicer_model_io::loader::object_world_z_extent;
use slicer_runtime::run::prepare_prepass_context;

const ROTATED_ID: &str = "rotated-box";
const IDENTITY_ID: &str = "identity-cube";
const TRANSLATED_ID: &str = "translated-cube";
const TRANSLATION_Z: f64 = 5.0;

/// Ten tops for the rotated, lifted box: world top 2.0 at
/// `first_layer_height = layer_height = 0.2`.
const ROTATED_TOPS: [f32; 10] = [0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 2.0];
/// Five tops for a 1 mm object at the same layer heights.
const UNIT_CUBE_TOPS: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
/// Thirty tops `0.2 * k` up to the translated cube's world top 6.0.
const TRANSLATED_TOP_COUNT: usize = 30;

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

/// Builds a one-object `MeshIR` whose `world_z_extent` is computed the way the
/// loader computes it, and asserts the literal extent as a precondition.
fn transformed_mesh(
    id: &str,
    mesh: IndexedTriangleSet,
    matrix: [f64; 16],
    expected_extent: Option<(f32, f32)>,
) -> Arc<MeshIR> {
    let object = ObjectMesh {
        id: id.to_string(),
        mesh,
        transform: Transform3d { matrix },
        ..Default::default()
    };
    let extent = object_world_z_extent(&object);
    assert_eq!(
        extent, expected_extent,
        "precondition: {id} must have the literal world Z extent"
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
    .expect("prepare_prepass_context must plan the transformed object");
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

/// 90° X rotation turns the box's 2 mm local Y extent into a 2 mm world Z
/// extent; lifted 2 mm it spans [0, 2], so the plan carries ten 0.2 mm tops
/// ending at 2.0.
#[test]
fn transformed_model_world_z_through_layer_plan() {
    let tops = planned_tops(rotated_box_mesh());

    assert_literal_schedule(&tops, &ROTATED_TOPS, "rotated box plan");
}

/// Baseline: an identity transform plans the cube's own 1 mm height.
#[test]
fn identity_transform_world_z_matches_object_local() {
    let tops = planned_tops(identity_cube_mesh());

    assert_literal_schedule(&tops, &UNIT_CUBE_TOPS, "identity cube plan");
}

/// A +5 mm Z translation moves the world top to 6.0, and the plan follows it
/// from the bed up: thirty tops, ending at 6.0, a strict extension of the
/// identity cube's plan.
#[test]
fn translated_model_plan_reaches_the_world_top() {
    let identity_tops = planned_tops(identity_cube_mesh());
    let translated_tops = planned_tops(translated_cube_mesh());

    assert_eq!(
        translated_tops.len(),
        TRANSLATED_TOP_COUNT,
        "the translated cube plans from the bed to its world top 6.0; got {translated_tops:?}"
    );
    assert!(
        (translated_tops[TRANSLATED_TOP_COUNT - 1] - (TRANSLATION_Z as f32 + 1.0)).abs() < 1.0e-4,
        "last top must be the world top, got {}",
        translated_tops[TRANSLATED_TOP_COUNT - 1]
    );
    assert_literal_schedule(
        &translated_tops[..UNIT_CUBE_TOPS.len()],
        &identity_tops,
        "the translated plan starts with the identity plan",
    );
}

fn identity_matrix() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn z_translation_matrix(tz: f64) -> [f64; 16] {
    let mut matrix = identity_matrix();
    // Column-major: index 14 is the Z translation (col 3, row 2).
    matrix[14] = tz;
    matrix
}

/// 90° about X, column-major: local Y maps to world -Z and local Z to world
/// +Y; the translation column lifts the result by `lift_z`.
fn rot90_x_matrix(lift_z: f64) -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, // X column
        0.0, 0.0, -1.0, 0.0, // Y column becomes -Z
        0.0, 1.0, 0.0, 0.0, // Z column becomes +Y
        0.0, 0.0, lift_z, 1.0,
    ]
}

fn rotated_box_mesh() -> Arc<MeshIR> {
    transformed_mesh(
        ROTATED_ID,
        box_its(1.0, 2.0, 1.0),
        rot90_x_matrix(2.0),
        Some((0.0, 2.0)),
    )
}

fn identity_cube_mesh() -> Arc<MeshIR> {
    transformed_mesh(
        IDENTITY_ID,
        unit_cube_its(),
        identity_matrix(),
        Some((0.0, 1.0)),
    )
}

fn translated_cube_mesh() -> Arc<MeshIR> {
    transformed_mesh(
        TRANSLATED_ID,
        unit_cube_its(),
        z_translation_matrix(TRANSLATION_Z),
        Some((5.0, 6.0)),
    )
}

/// Axis-aligned closed box with one corner at the origin and extents
/// `(x, y, z)`: 8 vertices, 12 triangles.
fn box_its(x: f32, y: f32, z: f32) -> IndexedTriangleSet {
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 { x, y: 0.0, z: 0.0 },
            Point3 { x, y, z: 0.0 },
            Point3 { x: 0.0, y, z: 0.0 },
            Point3 { x: 0.0, y: 0.0, z },
            Point3 { x, y: 0.0, z },
            Point3 { x, y, z },
            Point3 { x: 0.0, y, z },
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

fn unit_cube_its() -> IndexedTriangleSet {
    box_its(1.0, 1.0, 1.0)
}
