//! WORLD-Z + SYNC: multi-object planning on the docs/01 LCM sync grid.
//!
//! Every object is planned from the bed to its world top (`world_z_extent.1`,
//! `resolve_runtime_scopes` in `crates/slicer-runtime/src/run.rs`), and
//! `merge_different_heights` (`modules/core-modules/layer-planner-default/src/lib.rs`)
//! aligns uniform objects of different steps on sync planes at the highest
//! first-layer top plus multiples of the steps' LCM (100 nm units). Between
//! sync planes each object is present only on its own native planes; an object
//! that misses a sync plane takes one catch-up row up to it and restarts its
//! grid there (docs/01 "Catch-Up Layer Semantics").
//!
//! Fixtures are 1 mm unit cubes resting on the bed under different transforms
//! (A rotated 90° about X and lifted, B and C translated in XY), each with its
//! own `layer_height`.
//!
//! Regression inputs: the old merge gave every object a catch-up row on every
//! union plane and then credited its next native plane the full step, so A
//! (0.4 mm) printed at 0.4 and 0.8 and its 0.6 plane covered 0.2..0.6 twice.
//!
//! Verification: `cargo test -p slicer-runtime --test unit -- multi_object_transform_world_z_tdd::`

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, LayerPlanIR, MeshIR, ObjectConfig, ObjectMesh,
    Point3, Transform3d,
};
use slicer_model_io::loader::object_world_z_extent;
use slicer_runtime::run::{prepare_prepass_context, PrepassContext};

const OBJECT_A: &str = "object-a";
const OBJECT_B: &str = "object-b";
const OBJECT_C: &str = "object-c";

/// One expected row: `(z, is_catchup, catchup_z_bottom, effective_layer_height)`.
type Row = (f32, bool, f32, f32);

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

/// Runs the production prepass on `mesh` and returns its committed plan.
fn planned_plan(mesh: Arc<MeshIR>) -> Arc<LayerPlanIR> {
    let context: PrepassContext = prepare_prepass_context(
        mesh,
        global_config(),
        Vec::new(),
        &[core_modules_dir()],
        true,
        false,
    )
    .expect("prepare_prepass_context must plan the multi-object fixture");
    context
        .blackboard
        .layer_plan()
        .expect("layer planning must commit a LayerPlanIR")
        .clone()
}

fn close(left: f32, right: f32) -> bool {
    (left - right).abs() < 1.0e-5
}

/// `(z, is_sync_layer)` for every committed global layer.
fn plan_planes(plan: &LayerPlanIR) -> Vec<(f32, bool)> {
    plan.global_layers
        .iter()
        .map(|layer| (layer.z, layer.is_sync_layer))
        .collect()
}

fn assert_planes(plan: &LayerPlanIR, expected: &[(f32, bool)], label: &str) {
    let actual = plan_planes(plan);
    let matches = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(got, want)| close(got.0, want.0) && got.1 == want.1);
    assert!(
        matches,
        "{label}: (z, is_sync_layer) planes {actual:?} != expected {expected:?}"
    );
}

/// `object_id`'s rows in plan order (one region per object/layer).
fn object_rows(plan: &LayerPlanIR, object_id: &str) -> Vec<Row> {
    plan.global_layers
        .iter()
        .filter_map(|layer| {
            layer
                .active_regions
                .iter()
                .find(|region| region.object_id == object_id)
                .map(|region| {
                    (
                        layer.z,
                        region.is_catchup_layer,
                        region.catchup_z_bottom,
                        region.effective_layer_height,
                    )
                })
        })
        .collect()
}

fn assert_rows(plan: &LayerPlanIR, object_id: &str, expected: &[Row]) {
    let actual = object_rows(plan, object_id);
    let matches = actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(got, want)| {
            close(got.0, want.0) && got.1 == want.1 && close(got.2, want.2) && close(got.3, want.3)
        });
    assert!(
        matches,
        "{object_id}: rows (z, catch-up, bottom, height) {actual:?} != expected {expected:?}"
    );
    // The rows tile the object's band from the bed exactly once.
    let credited: f32 = actual.iter().map(|row| row.3).sum();
    let top = actual.last().map_or(0.0, |row| row.0);
    assert!(
        close(credited, top),
        "{object_id}: credited heights sum to {credited}, not its top {top}"
    );
}

/// The plan records exactly one participation entry per layer the object is
/// active in.
fn assert_participation_matches_active_layers(plan: &LayerPlanIR, object_id: &str) {
    let active_layers = object_rows(plan, object_id).len();
    let recorded = plan.object_participation.get(object_id).map_or(0, Vec::len);
    assert!(
        active_layers > 0,
        "{object_id} must be active in at least one global layer"
    );
    assert_eq!(
        recorded, active_layers,
        "{object_id}: object_participation length must match its active layer count"
    );
}

/// A (0.4 mm) and B (0.2 mm) share a 0.2 mm first layer, so LCM 0.4 puts sync
/// planes at 0.2, 0.6 and 1.0, all native for both. A is absent from B's 0.4
/// and 0.8 planes and every native plane is credited its own step.
#[test]
fn two_objects_align_on_lcm_sync_planes_without_catchups() {
    let plan = planned_plan(mesh_with(vec![object_a(0.4, None), object_b(0.2, None)]));

    assert_planes(
        &plan,
        &[
            (0.2, true),
            (0.4, false),
            (0.6, true),
            (0.8, false),
            (1.0, true),
        ],
        "two-object plan",
    );
    assert_rows(
        &plan,
        OBJECT_A,
        &[
            (0.2, false, 0.0, 0.2),
            (0.6, false, 0.0, 0.4),
            (1.0, false, 0.0, 0.4),
        ],
    );
    assert_rows(
        &plan,
        OBJECT_B,
        &[
            (0.2, false, 0.0, 0.2),
            (0.4, false, 0.0, 0.2),
            (0.6, false, 0.0, 0.2),
            (0.8, false, 0.0, 0.2),
            (1.0, false, 0.0, 0.2),
        ],
    );
    assert_participation_matches_active_layers(&plan, OBJECT_A);
    assert_participation_matches_active_layers(&plan, OBJECT_B);
}

/// Adding C (0.3 mm) moves the LCM to 1.2, so the only sync plane inside the
/// 1 mm objects is the 0.2 origin. A and B still coincide at 0.6 and 1.0, but
/// those planes are off the grid and stay unmarked.
#[test]
fn three_objects_mark_only_grid_sync_planes() {
    let plan = planned_plan(mesh_with(vec![
        object_a(0.4, None),
        object_b(0.2, None),
        object_c(0.3, None),
    ]));

    assert_planes(
        &plan,
        &[
            (0.2, true),
            (0.4, false),
            (0.5, false),
            (0.6, false),
            (0.8, false),
            (1.0, false),
            (1.1, false),
        ],
        "three-object plan",
    );
    assert_rows(
        &plan,
        OBJECT_A,
        &[
            (0.2, false, 0.0, 0.2),
            (0.6, false, 0.0, 0.4),
            (1.0, false, 0.0, 0.4),
        ],
    );
    assert_rows(
        &plan,
        OBJECT_C,
        &[
            (0.2, false, 0.0, 0.2),
            (0.5, false, 0.0, 0.3),
            (0.8, false, 0.0, 0.3),
            (1.1, false, 0.0, 0.3),
        ],
    );
    for object_id in [OBJECT_A, OBJECT_B, OBJECT_C] {
        assert_participation_matches_active_layers(&plan, object_id);
    }
}

/// docs/01's example: A at 0.2 mm, B at 0.3 mm with a 0.3 mm first layer.
/// The origin is B's first top 0.3 and the LCM is 0.6, so A takes one 0.1 mm
/// catch-up up to 0.3, restarts at 0.5, and meets B natively at the 0.9 sync.
#[test]
fn unequal_first_layers_catch_up_at_the_sync_origin() {
    let plan = planned_plan(mesh_with(vec![
        object_a(0.2, None),
        object_b(0.3, Some(0.3)),
    ]));

    assert_planes(
        &plan,
        &[
            (0.2, false),
            (0.3, true),
            (0.5, false),
            (0.6, false),
            (0.7, false),
            (0.9, true),
        ],
        "unequal-first-layer plan",
    );
    assert_rows(
        &plan,
        OBJECT_A,
        &[
            (0.2, false, 0.0, 0.2),
            (0.3, true, 0.2, 0.1),
            (0.5, false, 0.0, 0.2),
            (0.7, false, 0.0, 0.2),
            (0.9, false, 0.0, 0.2),
        ],
    );
    assert_rows(
        &plan,
        OBJECT_B,
        &[
            (0.3, false, 0.0, 0.3),
            (0.6, false, 0.0, 0.3),
            (0.9, false, 0.0, 0.3),
        ],
    );
}

/// One object: transform, per-object `layer_height` and optional
/// `initial_layer_print_height` (ingested as `ConfigScope::Object`), and the
/// loader's world-Z extent pinned against the literal value.
fn transformed_object(
    id: &str,
    matrix: [f64; 16],
    layer_height: f64,
    first_layer_height: Option<f64>,
) -> ObjectMesh {
    let mut data = HashMap::from([("layer_height".to_string(), ConfigValue::Float(layer_height))]);
    if let Some(first) = first_layer_height {
        data.insert(
            "initial_layer_print_height".to_string(),
            ConfigValue::Float(first),
        );
    }
    let object = ObjectMesh {
        id: id.to_string(),
        mesh: unit_cube_its(),
        transform: Transform3d { matrix },
        config: ObjectConfig { data },
        ..Default::default()
    };
    let extent = object_world_z_extent(&object);
    assert_eq!(
        extent,
        Some((0.0, 1.0)),
        "precondition: {id} must rest on the bed with world Z [0, 1]"
    );
    ObjectMesh {
        world_z_extent: extent,
        ..object
    }
}

/// A: rotated 90° about X and lifted onto the bed.
fn object_a(layer_height: f64, first: Option<f64>) -> ObjectMesh {
    transformed_object(OBJECT_A, rot90_x_lifted_matrix(), layer_height, first)
}

/// B: translated +5 mm in X.
fn object_b(layer_height: f64, first: Option<f64>) -> ObjectMesh {
    transformed_object(OBJECT_B, translation_matrix(5.0, 0.0), layer_height, first)
}

/// C: translated +5 mm in Y.
fn object_c(layer_height: f64, first: Option<f64>) -> ObjectMesh {
    transformed_object(OBJECT_C, translation_matrix(0.0, 5.0), layer_height, first)
}

fn mesh_with(objects: Vec<ObjectMesh>) -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects,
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

fn identity_matrix() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn translation_matrix(tx: f64, ty: f64) -> [f64; 16] {
    let mut matrix = identity_matrix();
    // Column-major: indices 12 and 13 are the X and Y translation.
    matrix[12] = tx;
    matrix[13] = ty;
    matrix
}

/// 90° about X, column-major: local Y maps to world -Z and local Z to world +Y.
/// 90° about X, lifted 1 mm so the unit cube rests on the bed.
fn rot90_x_lifted_matrix() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, // X column
        0.0, 0.0, -1.0, 0.0, // Y column becomes -Z
        0.0, 1.0, 0.0, 0.0, // Z column becomes +Y
        0.0, 0.0, 1.0, 1.0,
    ]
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
