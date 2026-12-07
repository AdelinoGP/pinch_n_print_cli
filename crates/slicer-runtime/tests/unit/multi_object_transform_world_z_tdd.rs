//! WORLD-Z: multi-object planning is the native union with catch-up rows, not
//! an LCM-quantised grid.
//!
//! Every object is planned bed-relative from `world_z_extent.1 -
//! world_z_extent.0`, and `merge_different_heights`
//! (`modules/core-modules/layer-planner-default/src/lib.rs`) merges the native
//! sequences: the global schedule is every object's native tops sorted and
//! deduped (tolerance 1e-6), and an object without a native top at a union Z up
//! to its own height takes a catch-up row whose `catchup_z_bottom` is its
//! previous participated Z and whose effective height is the gap.
//!
//! Fixtures: A is a unit cube rotated 90° about X (world Z [-1, 0], layer
//! height 0.4), B a unit cube translated +10 mm (world Z [10, 11], layer
//! height 0.2), C a unit cube translated +20 mm (world Z [20, 21], layer height
//! 0.3). All three are 1 mm tall.
//!
//! Regression inputs: an LCM(0.4, 0.2) = 0.4 mm grid would give the two-object
//! plan only three rows instead of five, and a world-space plan would put the
//! translated objects' tops at their world Z.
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

/// Two objects: A native [0.2, 0.6, 1.0] plus catch-ups, B native everywhere.
const TWO_OBJECT_TOPS: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
/// A's native (non-catch-up) layer tops. Native *effective heights* beyond the
/// first layer are deliberately not pinned: `merge_different_heights` credits a
/// native plane its full schedule step even after a catch-up row has covered
/// part of that band, which the packet records as an unverified `[FWD]`.
const A_NATIVE: [f32; 3] = [0.2, 0.6, 1.0];
/// A's catch-up `(z, catchup_z_bottom, effective_layer_height)` rows.
const A_CATCHUPS: [(f32, f32, f32); 2] = [(0.4, 0.2, 0.2), (0.8, 0.6, 0.2)];
/// B's native layer tops.
const B_NATIVE: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
/// B has no catch-up rows in the two-object plan.
const B_CATCHUPS: [(f32, f32, f32); 0] = [];

/// Three objects: the union grows the 0.5 and 1.1 planes, so B and A gain new
/// catch-ups and A and B stop at their own 1.0 height.
const THREE_OBJECT_TOPS: [f32; 7] = [0.2, 0.4, 0.5, 0.6, 0.8, 1.0, 1.1];
const THREE_A_NATIVE: [f32; 3] = [0.2, 0.6, 1.0];
const THREE_A_CATCHUPS: [(f32, f32, f32); 3] = [(0.4, 0.2, 0.2), (0.5, 0.4, 0.1), (0.8, 0.6, 0.2)];
const THREE_B_NATIVE: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
const THREE_B_CATCHUPS: [(f32, f32, f32); 1] = [(0.5, 0.4, 0.1)];
/// C's native layer tops at layer height 0.3.
const C_NATIVE: [f32; 4] = [0.2, 0.5, 0.8, 1.1];
const C_CATCHUPS: [(f32, f32, f32); 3] = [(0.4, 0.2, 0.2), (0.6, 0.5, 0.1), (1.0, 0.8, 0.2)];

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
fn planned_context(mesh: Arc<MeshIR>) -> PrepassContext {
    prepare_prepass_context(
        mesh,
        global_config(),
        Vec::new(),
        &[core_modules_dir()],
        true,
        false,
    )
    .expect("prepare_prepass_context must plan the multi-object fixture")
}

/// The committed plan's global layer tops, in Z order.
fn planned_tops(plan: &LayerPlanIR) -> Vec<f32> {
    plan.global_layers.iter().map(|layer| layer.z).collect()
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

/// One object's row in the committed plan: its layer top plus the region's
/// catch-up annotations.
struct ObjectRow {
    z: f32,
    is_catchup: bool,
    catchup_z_bottom: f32,
    effective_layer_height: f32,
}

/// `object_id`'s rows in `plan`, in layer order (one region per object/layer).
fn object_rows(plan: &LayerPlanIR, object_id: &str) -> Vec<ObjectRow> {
    plan.global_layers
        .iter()
        .filter_map(|layer| {
            layer
                .active_regions
                .iter()
                .find(|region| region.object_id == object_id)
                .map(|region| ObjectRow {
                    z: layer.z,
                    is_catchup: region.is_catchup_layer,
                    catchup_z_bottom: region.catchup_z_bottom,
                    effective_layer_height: region.effective_layer_height,
                })
        })
        .collect()
}

/// Asserts the object's native (non-catch-up) layer tops. Only the Z set is
/// pinned: the packet leaves native effective heights beyond the first layer
/// unpinned while the `merge_different_heights` double-credit stays an `[FWD]`.
fn assert_native_rows(rows: &[ObjectRow], expected: &[f32], label: &str) {
    let actual: Vec<f32> = rows
        .iter()
        .filter(|row| !row.is_catchup)
        .map(|row| row.z)
        .collect();
    assert_eq!(
        actual.len(),
        expected.len(),
        "{label}: native layer count must match the literal oracle; \
         got {actual:?}, expected {expected:?}"
    );
    for (index, (observed, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (observed - expected).abs() < 1.0e-5,
            "{label}: native row {index} must be z {expected}, got {observed} \
             (all native rows {actual:?})"
        );
    }
}

/// Asserts the object's catch-up `(z, catchup_z_bottom, effective)` rows.
fn assert_catchup_rows(rows: &[ObjectRow], expected: &[(f32, f32, f32)], label: &str) {
    let actual: Vec<(f32, f32, f32)> = rows
        .iter()
        .filter(|row| row.is_catchup)
        .map(|row| (row.z, row.catchup_z_bottom, row.effective_layer_height))
        .collect();
    assert_eq!(
        actual.len(),
        expected.len(),
        "{label}: catch-up count must match the literal oracle; \
         got {actual:?}, expected {expected:?}"
    );
    for (index, (observed, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (observed.0 - expected.0).abs() < 1.0e-5
                && (observed.1 - expected.1).abs() < 1.0e-5
                && (observed.2 - expected.2).abs() < 1.0e-5,
            "{label}: catch-up row {index} must be (z, bottom, effective) \
             {expected:?}, got {observed:?} (all catch-up rows {actual:?})"
        );
    }
}

/// The plan records exactly one participation entry per layer the object is
/// active in.
fn assert_participation_matches_active_layers(plan: &LayerPlanIR, object_id: &str) {
    let active_layers = plan
        .global_layers
        .iter()
        .filter(|layer| {
            layer
                .active_regions
                .iter()
                .any(|region| region.object_id == object_id)
        })
        .count();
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

/// Two objects with different transforms and layer heights share one union
/// schedule: B's five native tops, with A's three native tops and two catch-up
/// rows filling the gaps.
#[test]
fn multi_object_plan_is_native_union_with_catchups() {
    let context = planned_context(two_object_mesh());
    let plan = context
        .blackboard
        .layer_plan()
        .expect("layer planning must commit a LayerPlanIR");

    assert_literal_schedule(&planned_tops(&plan), &TWO_OBJECT_TOPS, "two-object plan");

    let a_rows = object_rows(&plan, OBJECT_A);
    assert_native_rows(&a_rows, &A_NATIVE, OBJECT_A);
    assert_catchup_rows(&a_rows, &A_CATCHUPS, OBJECT_A);

    let b_rows = object_rows(&plan, OBJECT_B);
    assert_native_rows(&b_rows, &B_NATIVE, OBJECT_B);
    assert_catchup_rows(&b_rows, &B_CATCHUPS, OBJECT_B);

    assert_participation_matches_active_layers(&plan, OBJECT_A);
    assert_participation_matches_active_layers(&plan, OBJECT_B);
}

/// Three objects add C's 0.3 mm native tops to the union, so both A and B take
/// a catch-up row at 0.5, and neither participates at C's 1.1 top above their
/// own 1.0 mm height.
#[test]
fn three_objects_three_transforms_plan_native_union() {
    let context = planned_context(three_object_mesh());
    let plan = context
        .blackboard
        .layer_plan()
        .expect("layer planning must commit a LayerPlanIR");

    assert_literal_schedule(
        &planned_tops(&plan),
        &THREE_OBJECT_TOPS,
        "three-object plan",
    );

    let a_rows = object_rows(&plan, OBJECT_A);
    assert_native_rows(&a_rows, &THREE_A_NATIVE, OBJECT_A);
    assert_catchup_rows(&a_rows, &THREE_A_CATCHUPS, OBJECT_A);

    let b_rows = object_rows(&plan, OBJECT_B);
    assert_native_rows(&b_rows, &THREE_B_NATIVE, OBJECT_B);
    assert_catchup_rows(&b_rows, &THREE_B_CATCHUPS, OBJECT_B);

    let c_rows = object_rows(&plan, OBJECT_C);
    assert_native_rows(&c_rows, &C_NATIVE, OBJECT_C);
    assert_catchup_rows(&c_rows, &C_CATCHUPS, OBJECT_C);

    let top_1_1 = plan
        .global_layers
        .iter()
        .find(|layer| (layer.z - 1.1).abs() < 1.0e-5)
        .expect("the three-object union must carry C's 1.1 top");
    for object_id in [OBJECT_A, OBJECT_B] {
        assert!(
            top_1_1
                .active_regions
                .iter()
                .all(|region| region.object_id != object_id),
            "{object_id}: a 1.0 mm object must not participate at 1.1; \
             got regions {:?}",
            top_1_1
                .active_regions
                .iter()
                .map(|region| region.object_id.as_str())
                .collect::<Vec<_>>()
        );
    }

    assert_participation_matches_active_layers(&plan, OBJECT_A);
    assert_participation_matches_active_layers(&plan, OBJECT_B);
    assert_participation_matches_active_layers(&plan, OBJECT_C);
}

/// One object: transform, per-object `layer_height` (ingested as
/// `ConfigScope::Object`), and the loader's world-Z extent pinned against the
/// literal value.
fn transformed_object(
    id: &str,
    mesh: IndexedTriangleSet,
    matrix: [f64; 16],
    layer_height: f64,
    expected_extent: (f32, f32),
) -> ObjectMesh {
    let object = ObjectMesh {
        id: id.to_string(),
        mesh,
        transform: Transform3d { matrix },
        config: ObjectConfig {
            data: HashMap::from([("layer_height".to_string(), ConfigValue::Float(layer_height))]),
        },
        ..Default::default()
    };
    let extent = object_world_z_extent(&object);
    assert_eq!(
        extent,
        Some(expected_extent),
        "precondition: {id} must have the literal world Z extent"
    );
    ObjectMesh {
        world_z_extent: extent,
        ..object
    }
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

/// A: 90° about X, world Z [-1, 0], layer height 0.4.
/// B: +10 mm Z translation, world Z [10, 11], layer height 0.2.
fn two_object_mesh() -> Arc<MeshIR> {
    mesh_with(vec![
        transformed_object(
            OBJECT_A,
            unit_cube_its(),
            rot90_x_matrix(),
            0.4,
            (-1.0, 0.0),
        ),
        transformed_object(
            OBJECT_B,
            unit_cube_its(),
            z_translation_matrix(10.0),
            0.2,
            (10.0, 11.0),
        ),
    ])
}

/// A: rotated (world Z [-1, 0], 0.4), B: +10 (world Z [10, 11], 0.2),
/// C: +20 (world Z [20, 21], 0.3).
fn three_object_mesh() -> Arc<MeshIR> {
    mesh_with(vec![
        transformed_object(
            OBJECT_A,
            unit_cube_its(),
            rot90_x_matrix(),
            0.4,
            (-1.0, 0.0),
        ),
        transformed_object(
            OBJECT_B,
            unit_cube_its(),
            z_translation_matrix(10.0),
            0.2,
            (10.0, 11.0),
        ),
        transformed_object(
            OBJECT_C,
            unit_cube_its(),
            z_translation_matrix(20.0),
            0.3,
            (20.0, 21.0),
        ),
    ])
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

/// 90° about X, column-major: local Y maps to world -Z and local Z to world +Y.
fn rot90_x_matrix() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, // X column
        0.0, 0.0, -1.0, 0.0, // Y column becomes -Z
        0.0, 1.0, 0.0, 0.0, // Z column becomes +Y
        0.0, 0.0, 0.0, 1.0,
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
