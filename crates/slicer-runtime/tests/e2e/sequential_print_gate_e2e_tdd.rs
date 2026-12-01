//! Packet 57 (AC-7): the sequential-print clearance gate is live in the real
//! slice path, and a `print_sequence = "by object"` run that passes it fails
//! closed until by-object emission exists (ticket 196).
//!
//! The validator's arithmetic is unit tested in
//! `crates/slicer-runtime/tests/unit/sequential_print_clearance_tdd.rs`. These
//! tests prove the *wiring*: `run_slice` reads the resolved `print_sequence`,
//! runs `Print::sequential_print_clearance_valid`'s port (`sequential_print.rs`)
//! before slicing, and refuses to emit a layer-major toolpath labelled
//! `by object`.
//!
//! Fixtures are two copies of `resources/20mm_cube.obj` (20 mm on a side) with
//! the second copy's vertices translated in X, so the raw edge gap is the
//! offset minus 20 mm. At the canonical defaults (`extruder_clearance_radius =
//! 40`) the inflated hulls require `2 * (0.5 * 40 - 0.1) = 39.8` mm of edge gap:
//! 10 mm collides, 80 mm clears.
//!
//! Verification: `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::{BoundingBox3, MeshIR, ObjectMesh, Point3};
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

fn cube_model(root: &Path) -> PathBuf {
    root.join("resources").join("20mm_cube.obj")
}

fn single_cube_mesh(root: &Path) -> MeshIR {
    slicer_model_io::load_model(&cube_model(root)).expect("20mm cube must load")
}

/// World-space bounding box over raw mesh vertices, matching what
/// `slicer_model_io::load_model` records (`compute_bounding_box_union` over the
/// untransformed mesh). The fixture's transforms are the all-zero
/// `Transform3d::default()`, which every host reader treats as identity.
fn world_bounding_box(objects: &[ObjectMesh]) -> BoundingBox3 {
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    for object in objects {
        for vertex in &object.mesh.vertices {
            min.x = min.x.min(vertex.x);
            min.y = min.y.min(vertex.y);
            min.z = min.z.min(vertex.z);
            max.x = max.x.max(vertex.x);
            max.y = max.y.max(vertex.y);
            max.z = max.z.max(vertex.z);
        }
    }
    BoundingBox3 { min, max }
}

/// Two copies of the 20 mm cube, ids `cube#0` and `cube#1`, the second offset
/// by `second_offset_x_mm` in X. Each copy is loaded independently so the
/// fixture owns its geometry, and the second copy's cached `world_z_extent` is
/// re-derived from its translated vertices.
fn two_cube_mesh(root: &Path, second_offset_x_mm: f32) -> MeshIR {
    let model = cube_model(root);
    let mut first = slicer_model_io::load_model(&model).expect("first 20mm cube must load");
    let mut second = slicer_model_io::load_model(&model).expect("second 20mm cube must load");
    assert_eq!(first.objects.len(), 1, "the OBJ must load as one object");
    assert_eq!(second.objects.len(), 1, "the OBJ must load as one object");

    let mut first = first.objects.remove(0);
    let mut second = second.objects.remove(0);
    first.id = "cube#0".to_string();
    second.id = "cube#1".to_string();

    for vertex in &mut second.mesh.vertices {
        vertex.x += second_offset_x_mm;
    }
    second.world_z_extent = slicer_model_io::loader::object_world_z_extent(&second);

    let objects = vec![first, second];
    let build_volume = world_bounding_box(&objects);
    MeshIR {
        schema_version: slicer_ir::CURRENT_MESH_IR_SCHEMA_VERSION,
        objects,
        build_volume,
    }
}

fn slice_options(root: &Path, mesh: MeshIR, config_path: Option<PathBuf>) -> SliceRunOptions {
    SliceRunOptions {
        mesh: Arc::new(mesh),
        model_label: String::from("sequential_print_gate_e2e_tdd"),
        module_dirs: vec![root.join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_path,
        ..Default::default()
    }
}

/// Write `{ "print_sequence": "<sequence>" }` to a temp JSON file, the same
/// way `printable_height_gate_tdd.rs` feeds a single host key.
fn config_with_print_sequence(dir: &Path, sequence: &str) -> PathBuf {
    let path = dir.join(format!(
        "print_sequence_{}.json",
        sequence.replace(' ', "_")
    ));
    std::fs::write(&path, format!(r#"{{ "print_sequence": "{sequence}" }}"#))
        .expect("config file must be writable");
    path
}

/// Write `{ "print_sequence": "by object", "extruder_clearance_radius": <radius> }`
/// to a temp JSON file, so the radius travels through the real resolver instead
/// of being set on a hand-built `SequentialPrintConfig`.
fn config_with_clearance_radius(dir: &Path, radius_mm: u32) -> PathBuf {
    let path = dir.join(format!("print_sequence_by_object_radius_{radius_mm}.json"));
    std::fs::write(
        &path,
        format!(r#"{{ "print_sequence": "by object", "extruder_clearance_radius": {radius_mm} }}"#),
    )
    .expect("config file must be writable");
    path
}

/// AC-7, collision half. A 10 mm edge gap is far below the default 39.8 mm
/// requirement, so the gate rejects the run with the canonical
/// `sequential_print_clearance_valid` message naming the later object.
#[test]
fn by_object_close_pair_is_rejected_by_the_clearance_gate() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by object");

    let err = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 30.0),
        Some(config_path),
    ))
    .expect_err("a 10 mm edge gap must fail the sequential clearance gate");

    let msg = err.to_string();
    assert!(
        msg.contains("is too close to others"),
        "error must carry the canonical clearance message, got: {msg}"
    );
    assert!(
        msg.contains("cube#1"),
        "error must name the offending object, got: {msg}"
    );
    assert!(
        msg.contains("required clearance 39.80 mm"),
        "error must carry the default 39.8 mm requirement, got: {msg}"
    );
}

/// AC-7, fail-closed half. An 80 mm edge gap clears the 39.8 mm requirement, so
/// the validator passes and the runner refuses by-object emission (ticket 196)
/// rather than emitting a layer-major toolpath labelled `by object`.
#[test]
fn by_object_clear_pair_fails_closed_on_emission() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by object");

    let err = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        Some(config_path),
    ))
    .expect_err("a valid by-object arrangement must still fail closed");

    let msg = err.to_string();
    assert!(
        msg.contains("by-object emission is not implemented"),
        "error must be the fail-closed emission message, got: {msg}"
    );
    assert!(
        msg.contains("196"),
        "error must name the follow-up ticket, got: {msg}"
    );
}

/// AC-7, control. The same colliding arrangement slices when the mode is
/// `by layer`: the gate is mode-gated, not a geometry gate.
#[test]
fn by_layer_close_pair_slices() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by layer");

    let outcome = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 30.0),
        Some(config_path),
    ))
    .expect("by layer must not run the sequential clearance gate");

    assert!(
        !outcome.gcode_text.is_empty(),
        "a by-layer slice must emit G-code"
    );
}

/// AC-7, single-object case. `sequential_print_clearance_valid` skips a scene
/// with one instance, so the validator passes; the run still fails closed
/// because by-object emission does not exist.
#[test]
fn single_object_by_object_fails_closed() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by object");

    let err = run_slice(slice_options(
        &root,
        single_cube_mesh(&root),
        Some(config_path),
    ))
    .expect_err("a single-object by-object run must fail closed");

    let msg = err.to_string();
    assert!(
        msg.contains("by-object emission is not implemented"),
        "single-object scenes must reach the fail-closed arm, got: {msg}"
    );
    assert!(
        !msg.contains("is too close to others"),
        "the validator must skip a single-object scene, got: {msg}"
    );
}

/// AC-11: a non-default clearance float reaches the validator through the real
/// resolver. The same +30 mm scene (10 mm edge gap) that the default radius 40
/// rejects passes at an authored radius 10: `d = 0.5 * 10 - 0.1 = 4.9`, so the
/// requirement is 9.8 mm and the run reaches the fail-closed emission arm
/// instead of the collision message. Only the configured radius can produce
/// that verdict; the canonical default 40 would collide.
#[test]
fn by_object_authored_clearance_radius_reaches_the_validator() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_clearance_radius(dir.path(), 10);

    let err = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 30.0),
        Some(config_path),
    ))
    .expect_err("a passing by-object arrangement must still fail closed");

    let msg = err.to_string();
    assert!(
        msg.contains("by-object emission is not implemented"),
        "the authored 10 mm radius must let the pair pass clearance, got: {msg}"
    );
    assert!(
        !msg.contains("is too close to others"),
        "the canonical default radius must not have driven the verdict, got: {msg}"
    );
}
